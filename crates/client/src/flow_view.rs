//! Phase 161 : l'eau qui coule, prête à dessiner. Un maillage par carré de [`FlowSheet`], refait
//! seulement quand l'eau y a changé.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use glam::{DVec3, Vec2, Vec3};
use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_liquid::{FlowField, FlowSheet, OpenLip, PATCH_SIDE, Patch, PatchKey, Wet, open_lips};
use se_render::{FlowMesh, FlowVertex};

/// Une vague déferle quand sa surface monte plus vite que cette part de sa célérité (Kennedy et
/// al., 2000).
const BREAKING: f32 = 0.65;
/// Nombre de Froude où un courant rapide se met à blanchir, puis est tout blanc.
const WHITE_WATER: [f32; 2] = [2.0, 5.0];
/// Épaisseur sous laquelle un film d'eau ne mousse pas (m).
const FILM: f32 = 0.01;
/// Durée de vie de l'écume (s).
const FOAM_LIFE: f32 = 1.4;
/// Un joueur qui arrive reçoit le décor pendant quelques images : son eau attend que plus rien de
/// neuf n'arrive pendant ce temps (s), sans quoi elle se verrait à travers des murs absents.
const SETTLED: f32 = 0.3;
/// Attente la plus longue (s).
const PATIENCE: f32 = 4.0;
/// Déplacement de la caméra qui fait relire l'eau d'un jeu en pause (m).
const MOVED: f32 = 2.0;

/// Étendue prête à dessiner.
pub(crate) struct FlowPicture {
    pub liquid: String,
    /// Gouttes : surfaces fermées.
    pub drops: bool,
    pub meshes: Vec<Arc<FlowMesh>>,
    pub center: Vec3,
    pub size: Vec2,
    /// Retard de l'image sur le dernier tick (s).
    pub lag: f32,
    /// Surface et profondeur à l'aplomb de la caméra, si elle est au-dessus ou dans l'eau.
    pub here: Option<(f32, f32)>,
}

struct Kept {
    patch: Arc<Patch>,
    mesh: Arc<FlowMesh>,
    foam: Vec<f32>,
}

#[derive(Default)]
struct Known {
    /// Eau calculée ici : relue à chaque tick.
    sheet: FlowSheet,
    tick: u64,
    /// D'où elle a été lue.
    eye: Vec3,
    kept: BTreeMap<PatchKey, Kept>,
    /// Bords où une chute remplace la nappe.
    lips: Vec<OpenLip>,
    recut: bool,
    /// Origine de l'image pour laquelle les maillages sont faits (phase 113).
    origin: DVec3,
    seen: bool,
    arrival: Arrival,
}

/// Arrivée d'un joueur : son décor est-il là ?
#[derive(Default)]
struct Arrival {
    settled: bool,
    entities: usize,
    /// Temps depuis le début, et depuis la dernière entité neuve (s).
    waited: f32,
    quiet: f32,
}

impl Arrival {
    /// `true` dès que l'eau peut se montrer.
    fn ready(&mut self, entities: usize, elapsed: f32) -> bool {
        if self.settled {
            return true;
        }
        self.waited += elapsed.min(0.25);
        self.quiet = if entities > self.entities {
            0.0
        } else {
            self.quiet + elapsed.min(0.25)
        };
        self.entities = entities;
        self.settled = self.quiet >= SETTLED || self.waited >= PATIENCE;
        self.settled
    }
}

impl Known {
    /// Prend les chutes ouvertes ; si elles changent, tous les maillages sont à refaire.
    fn cut(&mut self, lips: Vec<OpenLip>) {
        if self.lips != lips {
            self.lips = lips;
            self.recut = true;
        }
    }

    fn follow(&mut self, origin: DVec3) {
        let shift = (self.origin - origin).as_vec3();
        if shift != Vec3::ZERO {
            for kept in self.kept.values_mut() {
                move_by(&mut kept.mesh, shift);
            }
        }
        self.origin = origin;
    }
}

/// Décale un maillage gardé quand l'origine de l'image change.
pub(crate) fn move_by(mesh: &mut Arc<FlowMesh>, shift: Vec3) {
    for v in &mut Arc::make_mut(mesh).vertices {
        v.position = (Vec3::from(v.position) + shift).to_array();
    }
}

/// Maillages gardés d'une image à l'autre.
#[derive(Resource, Default)]
struct Meshes(HashMap<Entity, Known>);

/// Étendues qui coulent, vues du point `eye` du monde ; les positions rendues partent de
/// `origin`. `alpha` : avancée de l'image entre les deux derniers ticks.
pub(crate) fn pictures(
    world: &mut World,
    (eye, origin): (Vec3, DVec3),
    alpha: f32,
) -> Vec<FlowPicture> {
    let mut known = world.remove_resource::<Meshes>().unwrap_or_default();
    let step = world
        .get_resource::<se_core::FixedStep>()
        .map_or(0.05, |s| s.0);
    let tick = world.get_resource::<se_core::Tick>().map_or(0, |t| t.0);
    let mut out = Vec::new();
    for entry in known.0.values_mut() {
        entry.seen = false;
    }
    let mut local = world.query::<(Entity, &FlowField, &se_ecs::LiquidFlow)>();
    for (entity, field, flow) in local.iter(world) {
        let entry = known.0.entry(entity).or_default();
        entry.seen = true;
        entry.follow(origin);
        let elapsed = tick.wrapping_sub(entry.tick) as f32 * step;
        // En pause aussi, une caméra qui s'approche doit voir l'eau fine.
        let moved = entry.eye.distance(eye) > MOVED;
        if entry.tick != tick || moved || entry.kept.is_empty() {
            let skipped = tick != entry.tick.wrapping_add(1);
            entry
                .sheet
                .refresh(field.view(), &flow.liquid, eye, skipped);
            (entry.tick, entry.eye) = (tick, eye);
            entry.cut(open_lips(world, entity));
            let all = std::mem::take(&mut entry.recut);
            let seen = (&entry.sheet, entry.lips.as_slice());
            rebuild(&mut entry.kept, seen, all, elapsed, origin);
        }
        let lag = (1.0 - alpha.clamp(0.0, 1.0)) * step;
        out.push(picture(&entry.sheet, &entry.kept, (eye, origin), lag));
    }
    let mut received = world.query::<(Entity, &FlowSheet)>();
    let now = world
        .get_resource::<se_liquid::WaterClock>()
        .map_or(0.0, |c| c.0);
    let entities = world.entities().len() as usize;
    for (entity, sheet) in received.iter(world) {
        let entry = known.0.entry(entity).or_default();
        entry.seen = true;
        entry.follow(origin);
        // Le temps affiché, en millisecondes : il ne sert qu'à faire disparaître l'écume.
        let at = (now * 1e3).max(0.0) as u64;
        let elapsed = at.wrapping_sub(entry.tick) as f32 * 1e-3;
        entry.tick = at;
        entry.cut(open_lips(world, entity));
        let all = std::mem::take(&mut entry.recut);
        let seen = (sheet, entry.lips.as_slice());
        rebuild(&mut entry.kept, seen, all, elapsed.max(0.0), origin);
        if entry.arrival.ready(entities, elapsed.max(0.0)) {
            out.push(picture(sheet, &entry.kept, (eye, origin), 0.0));
        }
    }
    known.0.retain(|_, k| k.seen);
    if !known.0.is_empty() {
        world.insert_resource(known);
    }
    out
}

fn picture(
    sheet: &FlowSheet,
    kept: &BTreeMap<PatchKey, Kept>,
    (eye, origin): (Vec3, DVec3),
    lag: f32,
) -> FlowPicture {
    let size = Vec2::new(sheet.size[0] as f32, sheet.size[1] as f32) * sheet.cell;
    FlowPicture {
        liquid: sheet.liquid.clone(),
        drops: false,
        meshes: kept
            .values()
            .filter(|k| !k.mesh.indices.is_empty())
            .map(|k| Arc::clone(&k.mesh))
            .collect(),
        center: from_origin(sheet, origin) + Vec3::new(size.x, 0.0, size.y) / 2.0,
        size,
        lag,
        here: sheet
            .sample(eye)
            .filter(|s| eye.y > s.bed)
            .map(|s| (s.surface, s.depth())),
    }
}

/// Coin de l'étendue, mesuré depuis l'origine de l'image.
fn from_origin(sheet: &FlowSheet, origin: DVec3) -> Vec3 {
    (sheet.origin.as_dvec3() - origin).as_vec3()
}

/// Refait les maillages des carrés qui ont changé, ou dont un voisin a changé ; `all` : tous.
fn rebuild(
    kept: &mut BTreeMap<PatchKey, Kept>,
    (sheet, lips): (&FlowSheet, &[OpenLip]),
    all: bool,
    elapsed: f32,
    origin: DVec3,
) {
    let same = |key: &PatchKey| match (kept.get(key), sheet.patches.get(key)) {
        (Some(k), Some(p)) => Arc::ptr_eq(&k.patch, p),
        _ => false,
    };
    let mut changed: Vec<PatchKey> = sheet.patches.keys().copied().filter(|k| !same(k)).collect();
    changed.extend(kept.keys().filter(|k| !sheet.patches.contains_key(k)));
    // L'écume d'un carré arrêté finit de disparaître.
    let fading = |key: &PatchKey| {
        elapsed > 0.0
            && kept
                .get(key)
                .is_some_and(|k| k.foam.iter().any(|f| *f > 0.0))
    };
    let due: Vec<PatchKey> = sheet
        .patches
        .keys()
        .copied()
        .filter(|key| all || fading(key) || changed.iter().any(|c| c.touches(*key)))
        .collect();
    let built = se_core::par_map(&due, 2, |_, key| {
        let old = kept.get(key).map(|k| k.foam.as_slice());
        let base = from_origin(sheet, origin);
        mesh((sheet, lips), *key, old, elapsed, base)
    });
    kept.retain(|key, _| sheet.patches.contains_key(key));
    for (key, (mesh, foam)) in due.into_iter().zip(built) {
        if let Some(patch) = sheet.patches.get(&key) {
            let new = Kept {
                patch: Arc::clone(patch),
                mesh: Arc::new(mesh),
                foam,
            };
            kept.insert(key, new);
        }
    }
}

/// Lumière arrêtée par mètre d'eau (1/m) pour une eau faite tout entière de grains : `3 / d`,
/// divisé par six parce que les grains renvoient surtout la lumière vers l'avant. `d` = 50 µm : le
/// limon qui part avec le sable colore l'eau bien plus que lui.
const MURK: f32 = 3.0 / 50e-6 / 6.0;
/// Les quatre cases voisines.
const SIDES: [(i64, i64); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];

/// Ce que vaut un coin de case.
#[derive(Clone, Copy, Default)]
struct Corner {
    height: f32,
    slope: Vec2,
    flow: Vec2,
    depth: f32,
    /// Vitesse de montée de la surface (m/s).
    rise: f32,
    /// Part de grains dans l'eau.
    murk: f32,
}

impl Corner {
    fn mix(self, other: Self, t: f32) -> Self {
        let f = |a: f32, b: f32| a + (b - a) * t;
        Self {
            height: f(self.height, other.height),
            slope: self.slope.lerp(other.slope, t),
            flow: self.flow.lerp(other.flow, t),
            depth: f(self.depth, other.depth),
            rise: f(self.rise, other.rise),
            murk: f(self.murk, other.murk),
        }
    }
}

/// Un mur mince sépare-t-il deux eaux de hauteurs différentes, comme un barrage ? Une seule
/// surface ne peut pas relier les deux : chacune finit dans l'épaisseur du mur.
fn divides(sheet: &FlowSheet, level: u8, x: i64, z: i64) -> bool {
    let Some((patch, i)) = sheet.value(level, x, z) else {
        return false;
    };
    if patch.wet[i] != Wet::Shore || patch.bed[i] < patch.height[i] {
        return false;
    }
    let spacing = (1_u32 << level) as f32 * sheet.cell;
    let (low, high) = SIDES
        .iter()
        .filter_map(|(dx, dz)| sheet.value(level, x + dx, z + dz))
        // Le sol humide au pied du mur compte aussi : sa nappe s'y termine.
        .filter(|(patch, i)| patch.wet[*i] != Wet::Dry)
        .map(|(patch, i)| patch.height[i])
        .fold((f32::MAX, f32::MIN), |(l, h), s| (l.min(s), h.max(s)));
    high - low > spacing * 0.5
}

/// Hauteur de l'eau d'une case mouillée.
fn surface(sheet: &FlowSheet, level: u8, x: i64, z: i64) -> Option<f32> {
    let (patch, i) = sheet.value(level, x, z)?;
    (patch.wet[i] == Wet::Wet).then(|| patch.height[i])
}

/// Coin (`x`, `z`) de la trame du niveau `level` : la moyenne des cases autour. Au bord d'un
/// carré plus grossier, le coin suit son arête : la surface n'a pas de fente. `skip` écarte les
/// cases qui sont de l'autre côté d'une chute.
fn corner(
    sheet: &FlowSheet,
    level: u8,
    (x, z): (i64, i64),
    skip: &dyn Fn((i64, i64)) -> bool,
) -> Option<Corner> {
    let mut around = [None; 4];
    for (n, slot) in around.iter_mut().enumerate() {
        let (dx, dz) = (n as i64 % 2, n as i64 / 2);
        let (cx, cz) = (x - 1 + dx, z - 1 + dz);
        *slot = sheet
            .value(level, cx, cz)
            .filter(|_| !divides(sheet, level, cx, cz) && !skip((cx, cz)));
    }
    let coarsest = around
        .iter()
        .flatten()
        .map(|(p, _)| p.key.level)
        .max()
        .unwrap_or(level);
    if coarsest > level {
        let ratio = 1_i64 << (coarsest - level);
        let (cx, cz) = (x.div_euclid(ratio), z.div_euclid(ratio));
        let (rx, rz) = (x.rem_euclid(ratio), z.rem_euclid(ratio));
        let here = corner(sheet, coarsest, (cx, cz), &|_| false);
        if rx == 0 && rz == 0 {
            return here;
        }
        // Une seule des deux coordonnées tombe entre deux coins : on est sur une arête.
        let (next, t) = if rx != 0 {
            (corner(sheet, coarsest, (cx + 1, cz), &|_| false), rx)
        } else {
            (corner(sheet, coarsest, (cx, cz + 1), &|_| false), rz)
        };
        return match (here, next) {
            (Some(a), Some(b)) => Some(a.mix(b, t as f32 / ratio as f32)),
            (a, b) => a.or(b),
        };
    }
    let spacing = (1_u32 << level) as f32 * sheet.cell;
    let mut out = Corner::default();
    let (mut all, mut wet) = (0.0_f32, 0.0_f32);
    let mut surface = [None; 4];
    let mut discharge = [Vec2::ZERO; 4];
    for (n, (patch, i)) in around
        .iter()
        .enumerate()
        .filter_map(|(n, a)| Some((n, (*a)?)))
    {
        match patch.wet[i] {
            Wet::Dry => {}
            Wet::Shore => {
                all += 1.0;
                out.height += patch.height[i];
            }
            Wet::Wet => {
                all += 1.0;
                wet += 1.0;
                out.height += patch.height[i];
                let flow = Vec2::from(patch.flow[i]);
                let depth = (patch.height[i] - patch.bed[i]).max(0.0);
                out.flow += flow;
                out.depth += depth;
                surface[n] = Some(patch.height[i]);
                discharge[n] = flow * depth;
            }
        }
    }
    if all == 0.0 {
        return None;
    }
    out.height /= all;
    if wet > 0.0 {
        out.flow /= wet;
        out.depth /= wet;
        out.murk = sheet.murk(level, x, z);
    }
    for (axis, pairs) in [[(0, 1), (2, 3)], [(0, 2), (1, 3)]].into_iter().enumerate() {
        let steps: Vec<(f32, f32)> = pairs
            .iter()
            .filter_map(|&(a, b): &(usize, usize)| {
                let rise = surface[b]? - surface[a]?;
                Some((rise, discharge[b][axis] - discharge[a][axis]))
            })
            .collect();
        if !steps.is_empty() {
            let count = steps.len() as f32 * spacing;
            out.slope[axis] = steps.iter().map(|s| s.0).sum::<f32>() / count;
            // Conservation du volume : ce qui entre sans ressortir fait monter la surface.
            out.rise -= steps.iter().map(|s| s.1).sum::<f32>() / count;
        }
    }
    Some(out)
}

fn smooth([low, high]: [f32; 2], x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Part blanche de l'eau : déferlement et torrents.
fn whiteness(c: &Corner) -> f32 {
    if c.depth < FILM {
        return 0.0;
    }
    let celerity = (9.81 * c.depth).sqrt();
    let breaking = smooth([BREAKING * 0.3, BREAKING], c.rise / celerity);
    let torrent =
        smooth(WHITE_WATER, c.flow.length() / celerity) * smooth([0.5, 2.0], c.flow.length());
    (breaking * 0.8).max(torrent * 0.6)
}

/// Chute que la case `cell` rejoint à son coin `corner`, et le chemin qui y mène.
fn joined(lips: &[OpenLip], cell: (i64, i64), corner: (i64, i64)) -> Option<(Vec2, &OpenLip)> {
    (lips.iter()).find_map(|lip| Some((lip.joins(cell, corner)?, lip)))
}

fn mesh(
    (sheet, lips): (&FlowSheet, &[OpenLip]),
    key: PatchKey,
    old: Option<&[f32]>,
    elapsed: f32,
    base: Vec3,
) -> (FlowMesh, Vec<f32>) {
    const WIDE: usize = PATCH_SIDE + 1;
    let mut out = FlowMesh::default();
    let mut foam = vec![0.0; WIDE * WIDE];
    let Some(patch) = sheet.patches.get(&key) else {
        return (out, foam);
    };
    let first = |rank: u16| i64::from(rank) * PATCH_SIDE as i64;
    let (x0, z0) = (first(key.x), first(key.z));
    let spacing = (1_u32 << key.level) as f32 * sheet.cell;
    let limit = Vec2::new(sheet.size[0] as f32, sheet.size[1] as f32) * sheet.cell;
    let keep = (-elapsed / FOAM_LIFE).exp();
    let mut index = vec![u16::MAX; WIDE * WIDE];
    // `cell` : la case servie. Au bord d'une chute, chaque côté a ses propres coins.
    let mut vertex = |out: &mut FlowMesh, cell: (i64, i64), x: usize, z: usize| -> Option<u16> {
        let at = z * WIDE + x;
        let (gx, gz) = (x0 + x as i64, z0 + z as i64);
        let around = [(gx - 1, gz - 1), (gx, gz - 1), (gx - 1, gz), (gx, gz)];
        let skip = |other| key.level == 0 && lips.iter().any(|lip| lip.parts(cell, other));
        let cut = !lips.is_empty() && around.into_iter().any(skip);
        if index[at] != u16::MAX && !cut {
            return Some(index[at]);
        }
        let mut c = corner(sheet, key.level, (gx, gz), &skip)?;
        let kept = old.map_or(0.0, |o| o[at]) * keep;
        let white = whiteness(&c).max(if kept < 0.01 { 0.0 } else { kept });
        foam[at] = white;
        let mut place = (Vec2::new(gx as f32, gz as f32) * spacing).min(limit);
        if cut && let Some((out, lip)) = joined(lips, cell, (gx, gz)) {
            // La nappe avance jusque dans la lame, à la même épaisseur.
            let deep = c.depth.min(2.0 * lip.radius);
            place += out;
            c.height -= c.depth - deep;
            c.depth = deep;
        }
        let rank = out.vertices.len() as u16;
        if !cut {
            index[at] = rank;
        }
        out.vertices.push(FlowVertex {
            position: (base + Vec3::new(place.x, c.height, place.y)).to_array(),
            slope: c.slope.to_array(),
            flow: c.flow.to_array(),
            depth: c.depth,
            rise: c.rise,
            foam: white,
            murk: MURK * c.murk,
        });
        Some(rank)
    };
    for z in 0..PATCH_SIDE {
        for x in 0..PATCH_SIDE {
            if patch.wet[z * PATCH_SIDE + x] == Wet::Dry {
                continue;
            }
            let (gx, gz) = (x0 + x as i64, z0 + z as i64);
            if divides(sheet, key.level, gx, gz) {
                // Chaque eau se prolonge jusqu'au milieu du mur, à sa propre hauteur.
                for (dx, dz) in SIDES {
                    if surface(sheet, key.level, gx + dx, gz + dz).is_none() {
                        continue;
                    }
                    let at = |side: i64, across: usize| match side {
                        -1 => 0,
                        1 => 1,
                        _ => across,
                    };
                    let edge =
                        [0, 1].map(|n| vertex(&mut out, (gx, gz), x + at(dx, n), z + at(dz, n)));
                    if let [Some(a), Some(b)] = edge {
                        let [c, d] = [a, b].map(|near| {
                            let mut inner = out.vertices[usize::from(near)];
                            inner.position[0] -= dx as f32 * spacing * 0.5;
                            inner.position[2] -= dz as f32 * spacing * 0.5;
                            out.vertices.push(inner);
                            out.vertices.len() as u16 - 1
                        });
                        // Même sens que les autres cases, vues du dessus.
                        if dx > dz {
                            out.indices.extend([c, d, a, a, d, b]);
                        } else {
                            out.indices.extend([a, b, c, c, b, d]);
                        }
                    }
                }
                continue;
            }
            let corners = [(0, 0), (0, 1), (1, 0), (1, 1)]
                .map(|(dx, dz)| vertex(&mut out, (gx, gz), x + dx, z + dz));
            if let [Some(a), Some(b), Some(c), Some(d)] = corners {
                out.indices.extend([a, b, c, c, b, d]);
            }
        }
    }
    (out, foam)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L'eau d'un joueur qui arrive attend ses murs, mais jamais plus de quelques secondes.
    #[test]
    fn water_waits_for_the_walls_of_a_new_player() {
        let mut arrival = Arrival::default();
        for image in 1..=30 {
            assert!(!arrival.ready(image * 10, 1.0 / 60.0));
        }
        let shown = (0..60).find(|_| arrival.ready(300, 1.0 / 60.0));
        assert!((15..20).contains(&shown.unwrap()), "{shown:?}");
        // Des entités neuves ne la cachent plus.
        assert!(arrival.ready(1000, 1.0 / 60.0));
        let mut crowded = Arrival::default();
        let shown = (1..1000).find(|i| crowded.ready(i * 10, 1.0 / 60.0));
        assert!((235..245).contains(&shown.unwrap()), "{shown:?}");
    }

    /// Un barrage d'une case, 2,8 m d'eau d'un côté et une flaque de l'autre : aucune nappe ne
    /// relie les deux, et chacune entre dans le mur, tournée vers le haut.
    #[test]
    fn dam_between_two_waters_shows_no_curtain() {
        const DAM: usize = 16;
        for (turned, beyond) in [
            (false, Wet::Wet),
            (true, Wet::Wet),
            (false, Wet::Shore),
            (true, Wet::Shore),
        ] {
            let key = PatchKey {
                level: 0,
                x: 0,
                z: 0,
            };
            let count = PATCH_SIDE * PATCH_SIDE;
            let mut patch = Patch {
                key,
                height: vec![0.0; count],
                bed: vec![0.0; count],
                flow: vec![[0.0; 2]; count],
                wet: vec![Wet::Wet; count],
                murk: [0; 16],
            };
            for i in 0..count {
                let across = if turned {
                    i % PATCH_SIDE
                } else {
                    i / PATCH_SIDE
                };
                patch.height[i] = if across < DAM { 2.8 } else { 0.02 };
                if across > DAM {
                    patch.wet[i] = beyond;
                }
                if across == DAM {
                    (patch.height[i], patch.bed[i], patch.wet[i]) = (1.41, 3.2, Wet::Shore);
                }
            }
            let mut sheet = FlowSheet::default();
            sheet.cell = 0.4;
            sheet.size = [PATCH_SIDE as u32; 2];
            sheet.patches.insert(key, Arc::new(patch));
            let (mesh, _) = mesh((&sheet, &[]), key, None, 0.0, Vec3::ZERO);
            let middle = (DAM as f32 + 0.5) * 0.4;
            let mut reach = [f32::MIN, f32::MAX];
            for v in &mesh.vertices {
                let across = v.position[if turned { 0 } else { 2 }];
                if v.position[1] > 2.7 {
                    reach[0] = reach[0].max(across);
                } else {
                    assert!(v.position[1] < 0.1, "nappe à {:?}", v.position);
                    reach[1] = reach[1].min(across);
                }
            }
            assert!((reach[0] - middle).abs() < 1e-4, "{reach:?}");
            if beyond == Wet::Wet {
                assert!((reach[1] - middle).abs() < 1e-4, "{reach:?}");
            }
            for t in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] =
                    [0, 1, 2].map(|n| Vec3::from(mesh.vertices[usize::from(t[n])].position));
                assert!(
                    (b - a).cross(c - a).y > 0.0,
                    "triangle retourné : {a} {b} {c}"
                );
            }
        }
    }

    /// Là où une chute est ouverte, la nappe s'arrête au bord, à plat de chaque côté ; sans elle,
    /// un rideau relie toujours les deux niveaux.
    #[test]
    fn an_open_fall_cuts_the_sheet_at_its_lip() {
        const LIP: usize = 12;
        let key = PatchKey {
            level: 0,
            x: 0,
            z: 0,
        };
        let count = PATCH_SIDE * PATCH_SIDE;
        let high = |i: usize| i % PATCH_SIDE < LIP;
        let patch = Patch {
            key,
            height: (0..count)
                .map(|i| if high(i) { 1.02 } else { 0.02 })
                .collect(),
            bed: (0..count)
                .map(|i| if high(i) { 1.0 } else { 0.0 })
                .collect(),
            flow: vec![[0.3, 0.0]; count],
            wet: vec![Wet::Wet; count],
            murk: [0; 16],
        };
        let mut sheet = FlowSheet::default();
        sheet.cell = 0.05;
        sheet.size = [PATCH_SIDE as u32; 2];
        sheet.patches.insert(key, Arc::new(patch));
        let lip = OpenLip {
            axis: 0,
            rank: LIP as i64,
            along: [0, PATCH_SIDE as i64],
            onward: true,
            radius: 0.008,
        };
        let steep = |lips: &[OpenLip]| {
            let (mesh, _) = mesh((&sheet, lips), key, None, 0.0, Vec3::ZERO);
            let height = |i: u16| mesh.vertices[usize::from(i)].position[1];
            let tilted = (mesh.indices.as_chunks::<3>().0.iter())
                .filter(|t| {
                    (height(t[0]) - height(t[1]))
                        .abs()
                        .max((height(t[0]) - height(t[2])).abs())
                        > 0.01
                })
                .count();
            (tilted, mesh.indices.len())
        };
        let (open, whole) = steep(&[]);
        let (cut, kept) = steep(&[lip]);
        assert!(open > 0);
        assert_eq!((cut, kept), (0, whole));
        // Celle du haut avance jusqu'à la lame et en prend l'épaisseur ; celle du bas reste au bord.
        let (mesh, _) = mesh((&sheet, &[lip]), key, None, 0.0, Vec3::ZERO);
        let edge = LIP as f32 * 0.05;
        let near = |v: &&FlowVertex| (v.position[0] - edge).abs() < 0.01;
        for v in mesh.vertices.iter().filter(near) {
            let [x, y, _] = v.position;
            let (at, high) = if y > 0.5 {
                (edge + 0.008, 1.016)
            } else {
                (edge, 0.02)
            };
            assert!((x - at).abs() < 1e-5 && (y - high).abs() < 1e-5, "{x} {y}");
        }
    }
}
