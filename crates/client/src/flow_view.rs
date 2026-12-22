//! Phase 161 : l'eau qui coule, prête à dessiner. Un maillage par carré de [`FlowSheet`], refait
//! seulement quand l'eau y a changé.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::{DVec3, Vec2, Vec3};
use se_liquid::{FlowField, FlowSheet, PATCH_SIDE, Patch, PatchKey, Wet};
use se_render::{FlowMesh, FlowVertex};

/// Une vague déferle quand sa surface monte plus vite que cette part de sa célérité (Kennedy et
/// al., 2000).
const BREAKING: f32 = 0.65;
/// Nombre de Froude où un courant rapide se met à blanchir, puis est tout blanc.
const WHITE_WATER: [f32; 2] = [1.6, 3.5];
/// Épaisseur sous laquelle un film d'eau ne mousse pas (m).
const FILM: f32 = 0.01;
/// Durée de vie de l'écume (s).
const FOAM_LIFE: f32 = 2.5;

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
    kept: BTreeMap<PatchKey, Kept>,
    /// Origine de l'image pour laquelle les maillages sont faits (phase 113).
    origin: DVec3,
    seen: bool,
}

impl Known {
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
        if entry.tick != tick || entry.kept.is_empty() {
            let skipped = tick != entry.tick.wrapping_add(1);
            entry
                .sheet
                .refresh(field.view(), &flow.liquid, eye, skipped);
            entry.tick = tick;
            let sheet = &entry.sheet;
            rebuild(&mut entry.kept, sheet, elapsed, origin);
        }
        let lag = (1.0 - alpha.clamp(0.0, 1.0)) * step;
        out.push(picture(&entry.sheet, &entry.kept, (eye, origin), lag));
    }
    let mut received = world.query::<(Entity, &FlowSheet)>();
    let now = world
        .get_resource::<se_liquid::WaterClock>()
        .map_or(0.0, |c| c.0);
    for (entity, sheet) in received.iter(world) {
        let entry = known.0.entry(entity).or_default();
        entry.seen = true;
        entry.follow(origin);
        // Le temps affiché, en millisecondes : il ne sert qu'à faire disparaître l'écume.
        let at = (now * 1e3).max(0.0) as u64;
        let elapsed = at.wrapping_sub(entry.tick) as f32 * 1e-3;
        entry.tick = at;
        rebuild(&mut entry.kept, sheet, elapsed.max(0.0), origin);
        out.push(picture(sheet, &entry.kept, (eye, origin), 0.0));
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

/// Refait les maillages des carrés qui ont changé, ou dont un voisin a changé.
fn rebuild(kept: &mut BTreeMap<PatchKey, Kept>, sheet: &FlowSheet, elapsed: f32, origin: DVec3) {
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
        .filter(|key| fading(key) || changed.iter().any(|c| c.touches(*key)))
        .collect();
    let built = se_core::par_map(&due, 2, |_, key| {
        let old = kept.get(key).map(|k| k.foam.as_slice());
        mesh(sheet, *key, old, elapsed, from_origin(sheet, origin))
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

/// Ce que vaut un coin de case.
#[derive(Clone, Copy, Default)]
struct Corner {
    height: f32,
    slope: Vec2,
    flow: Vec2,
    depth: f32,
    /// Vitesse de montée de la surface (m/s).
    rise: f32,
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
        }
    }
}

/// Coin (`x`, `z`) de la trame du niveau `level` : la moyenne des cases autour. Au bord d'un
/// carré plus grossier, le coin suit son arête : la surface n'a pas de fente.
fn corner(sheet: &FlowSheet, level: u8, x: i64, z: i64) -> Option<Corner> {
    let mut around = [None; 4];
    for (n, slot) in around.iter_mut().enumerate() {
        let (dx, dz) = (n as i64 % 2, n as i64 / 2);
        *slot = sheet.value(level, x - 1 + dx, z - 1 + dz);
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
        let here = corner(sheet, coarsest, cx, cz);
        if rx == 0 && rz == 0 {
            return here;
        }
        // Une seule des deux coordonnées tombe entre deux coins : on est sur une arête.
        let (next, t) = if rx != 0 {
            (corner(sheet, coarsest, cx + 1, cz), rx)
        } else {
            (corner(sheet, coarsest, cx, cz + 1), rz)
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
    breaking.max(torrent * 0.8)
}

fn mesh(
    sheet: &FlowSheet,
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
    let mut vertex = |out: &mut FlowMesh, x: usize, z: usize| -> Option<u16> {
        let at = z * WIDE + x;
        if index[at] != u16::MAX {
            return Some(index[at]);
        }
        let (gx, gz) = (x0 + x as i64, z0 + z as i64);
        let c = corner(sheet, key.level, gx, gz)?;
        let kept = old.map_or(0.0, |o| o[at]) * keep;
        let white = whiteness(&c).max(if kept < 0.01 { 0.0 } else { kept });
        foam[at] = white;
        let place = (Vec2::new(gx as f32, gz as f32) * spacing).min(limit);
        index[at] = out.vertices.len() as u16;
        out.vertices.push(FlowVertex {
            position: (base + Vec3::new(place.x, c.height, place.y)).to_array(),
            slope: c.slope.to_array(),
            flow: c.flow.to_array(),
            depth: c.depth,
            rise: c.rise,
            foam: white,
        });
        Some(index[at])
    };
    for z in 0..PATCH_SIDE {
        for x in 0..PATCH_SIDE {
            if patch.wet[z * PATCH_SIDE + x] == Wet::Dry {
                continue;
            }
            let corners =
                [(0, 0), (0, 1), (1, 0), (1, 1)].map(|(dx, dz)| vertex(&mut out, x + dx, z + dz));
            if let [Some(a), Some(b), Some(c), Some(d)] = corners {
                out.indices.extend([a, b, c, c, b, d]);
            }
        }
    }
    (out, foam)
}
