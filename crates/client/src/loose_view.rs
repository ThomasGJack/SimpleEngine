//! Phase 176 : sable, neige et boue à l'écran. Le relief du sol est découpé en morceaux ; seuls
//! ceux qui ont changé sont refaits, et plus gros quand ils sont loin.

use std::collections::HashMap;

use anyhow::{Context, Result};
use glam::{DVec3, IVec2, Mat4, Vec2, Vec3};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{LooseGround, SoilKind, Transform3d};
use se_grains::{Bed, GroundBed, Matter, Nature, is_bare};
use se_physics::Physics3d;
use se_render::grains::{GrainLaw, GrainMatter};

use crate::grain_view::{Mover, Movers, Opened, Zone};
use se_render::{
    DetailVertex, GpuContext, ImageData, InstanceList, MaterialData, MaterialMaps, MeshData,
    ModelData, ModelId, ModelInstance, Renderer3d, Skeleton, TextureMap, UvPlace, Vertex3d,
};

/// Côté d'un morceau (colonnes).
const PIECE: i32 = 32;
/// Morceaux refaits par image, au plus ; tous pour une image isolée.
const REBUILT: usize = 24;
/// Distance, en côtés de morceau, où la maille double de taille.
const NEAR: f32 = 8.0;
/// Côté réel d'une image de matière (m), et en pixels.
pub(crate) const PATCH: f32 = 1.6;
const PIXELS: usize = 512;
/// Une colonne vide passe sous le décor (m).
const UNDER: f32 = 0.03;

struct Piece {
    revision: u64,
    step: i32,
    /// Creusé pour laisser la place à des grains.
    open: bool,
    /// `None` : rien à montrer.
    model: Option<ModelId>,
}

#[derive(Default)]
struct Shown {
    pieces: HashMap<IVec2, Piece>,
    corner: DVec3,
    kind: SoilKind,
    size: IVec2,
    /// Grains autour de ce qui remue le sol.
    zone: Option<Zone>,
}

/// Sols dessinés (ressource non-`Send` du monde côté client).
#[derive(Default)]
pub struct LooseView {
    /// Par moteur de rendu et entité : un modèle appartient à un moteur précis.
    shown: HashMap<(usize, Entity), Shown>,
    /// Modèle qui prête ses images aux autres, par moteur et matière.
    looks: HashMap<(usize, u8), ModelId>,
    free: HashMap<usize, Vec<ModelId>>,
    /// Sols d'une scène qui ne tourne pas : montrés sans rien ajouter à la scène.
    still: HashMap<Entity, GroundBed>,
    movers: Movers,
}

/// Ajoute à l'image les sols meubles de `world`. `eye` et les instances sont mesurés depuis
/// `origin`. `all` : refait tout ce qui a changé, même beaucoup.
pub(crate) fn draw(
    world: &mut World,
    gpu: &GpuContext,
    renderer: &mut Renderer3d,
    (eye, origin): (Vec3, DVec3),
    (instant, alpha): (f64, f32),
    all: bool,
    out: &mut InstanceList,
) {
    let mut query = world.query::<(Entity, &LooseGround, &Transform3d, Option<&GroundBed>)>();
    let none = query.iter(world).next().is_none();
    let known = world.remove_non_send::<LooseView>();
    if none && known.is_none() {
        return;
    }
    let mut view = known.unwrap_or_default();
    let movers = view.movers.read(world, eye.as_dvec3() + origin, alpha);
    let owner = std::ptr::from_ref::<Renderer3d>(renderer) as usize;
    let physics = world.get_resource::<Physics3d>();
    let mut alive = Vec::new();
    let mut still = std::mem::take(&mut view.still);
    for (entity, ground, at, live) in query.iter(world) {
        alive.push(entity);
        let bed = if let Some(bed) = live {
            still.remove(&entity);
            bed
        } else {
            let fits = |b: &GroundBed| b.is_from(ground, at.position());
            if !still.get(&entity).is_some_and(fits) {
                let mut bed = GroundBed::new(ground, at.position());
                if let Some(physics) = physics {
                    bed.lie_on(physics, entity);
                }
                still.insert(entity, bed);
            }
            let Some(bed) = still.get(&entity) else {
                continue;
            };
            bed
        };
        let seen = Seen {
            eye,
            origin,
            instant,
            movers: &movers,
            all,
        };
        if let Err(e) = view.show(gpu, renderer, (owner, entity), bed, &seen, out) {
            eprintln!("[rendu] sol meuble : {e:#}");
        }
    }
    still.retain(|e, _| alive.contains(e));
    view.still = still;
    let gone: Vec<(usize, Entity)> = (view.shown.keys())
        .filter(|(o, e)| *o == owner && !alive.contains(e))
        .copied()
        .collect();
    for id in gone {
        if let Some(old) = view.shown.remove(&id) {
            renderer.drop_grains(id.1.to_bits());
            view.drop_pieces(owner, old);
        }
    }
    world.insert_non_send(view);
}

/// Ce qui change d'une image à l'autre.
struct Seen<'a> {
    eye: Vec3,
    origin: DVec3,
    instant: f64,
    movers: &'a [Mover],
    all: bool,
}

impl LooseView {
    /// Grains qui habillent en ce moment les sols remués, toutes vues confondues.
    #[must_use]
    pub fn grains(&self) -> u32 {
        let zones = self.shown.values().filter_map(|s| s.zone.as_ref());
        zones.map(Zone::grains).sum()
    }

    /// Le GPU a été perdu (phase 120) : tout se recrée.
    pub fn gpu_lost(&mut self) {
        self.shown.clear();
        self.looks.clear();
        self.free.clear();
    }

    fn drop_pieces(&mut self, owner: usize, old: Shown) {
        let free = self.free.entry(owner).or_default();
        free.extend(old.pieces.into_values().filter_map(|p| p.model));
    }

    fn show(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut Renderer3d,
        id: (usize, Entity),
        ground: &GroundBed,
        seen: &Seen<'_>,
        out: &mut InstanceList,
    ) -> Result<()> {
        let (eye, origin, all) = (seen.eye, seen.origin, seen.all);
        let bed = &ground.bed;
        let (owner, kind) = (id.0, bed.kind());
        if self
            .looks
            .get(&(owner, kind as u8))
            .is_some_and(|m| m.0 as usize >= renderer.model_count())
        {
            // Un autre moteur de rendu, au même endroit de la mémoire.
            self.gpu_lost();
        }
        let look = match self.looks.get(&(owner, kind as u8)) {
            Some(look) => *look,
            None => {
                let look = renderer.load_dynamic_model(gpu, &sample(kind)?, None)?;
                self.looks.insert((owner, kind as u8), look);
                look
            }
        };
        let mut shown = self.shown.remove(&id).unwrap_or_default();
        if shown.corner != ground.corner || shown.kind != kind || shown.size != bed.size() {
            self.drop_pieces(owner, std::mem::take(&mut shown));
            (shown.corner, shown.kind, shown.size) = (ground.corner, kind, bed.size());
        }
        let zone = shown.zone.get_or_insert_with(|| Zone::new(id.1.to_bits()));
        zone.advance(
            gpu,
            renderer,
            ground,
            look,
            (eye, origin),
            seen.instant,
            seen.movers,
        );
        let opened = zone.opened();
        let count = (bed.size() - 1 + PIECE - 1) / PIECE;
        let side = bed.cell() * PIECE as f32;
        let place = |piece: IVec2| {
            let at = piece.as_vec2() * side;
            (ground.corner - origin).as_vec3() + Vec3::new(at.x, 0.0, at.y)
        };
        // Les plus proches d'abord : ce sont eux qu'on regarde changer.
        let mut due: Vec<(f32, IVec2, i32, u64, bool)> = Vec::new();
        for z in 0..count.y {
            for x in 0..count.x {
                let piece = IVec2::new(x, z);
                let revision = newest(bed, piece);
                let middle = place(piece) + Vec3::new(side, 0.0, side) * 0.5;
                let away = (eye - middle).length();
                let old = shown.pieces.get(&piece);
                let step = coarseness(away / side, old.map(|p| p.step));
                let open = opened.any(piece * PIECE, (piece + 1) * PIECE);
                let stale = |p: &Piece| p.revision != revision || p.step != step;
                if old.is_none_or(|p| stale(p) || p.open || open) {
                    // La place laissée aux grains ne peut pas attendre.
                    let away = if open { 0.0 } else { away };
                    due.push((away, piece, step, revision, open));
                }
            }
        }
        due.sort_by(|a, b| a.0.total_cmp(&b.0));
        if !all && !shown.pieces.is_empty() {
            due.truncate(REBUILT);
        }
        let meshes = se_core::par_map(&due, 2, |_, (_, piece, step, ..)| {
            mesh(bed, &opened, *piece, *step)
        });
        for ((_, piece, step, revision, open), mesh) in due.into_iter().zip(meshes) {
            let old = shown.pieces.remove(&piece).and_then(|p| p.model);
            let model = if let Some(mesh) = mesh {
                let slot = old.or_else(|| self.free.get_mut(&owner).and_then(Vec::pop));
                let data = model(mesh, kind, Vec::new());
                Some(renderer.load_dynamic_model_like(gpu, &data, slot, look)?)
            } else {
                self.free.entry(owner).or_default().extend(old);
                None
            };
            let new = Piece {
                revision,
                step,
                open,
                model,
            };
            shown.pieces.insert(piece, new);
        }
        let at = Mat4::from_translation(place(IVec2::ZERO));
        let models = shown.pieces.values().filter_map(|p| p.model);
        out.extend(models.map(|model| ModelInstance::new(model, at)));
        self.shown.insert(id, shown);
        Ok(())
    }
}

/// Dernier changement dans un morceau ou juste à côté : les normales du bord en dépendent.
fn newest(bed: &Bed, piece: IVec2) -> u64 {
    let tile = se_grains::bed::TILE;
    let low = (piece * PIECE - 1).max(IVec2::ZERO) / tile;
    let high = ((piece + 1) * PIECE + 1).min(bed.size() - 1) / tile;
    let mut out = 0;
    for z in low.y..=high.y {
        for x in low.x..=high.x {
            out = out.max(bed.tile_revision(IVec2::new(x, z)));
        }
    }
    out
}

/// Colonnes entre deux sommets, pour un morceau à `away` côtés de l'œil.
fn coarseness(away: f32, now: Option<i32>) -> i32 {
    let level = |away: f32| (away / NEAR).max(1.0).log2().floor().clamp(0.0, 3.0) as u32;
    // Un peu d'avance dans les deux sens, pour ne pas hésiter à la limite.
    match now {
        Some(step) if step == 1 << level(away * 0.92) || step == 1 << level(away * 1.08) => step,
        _ => 1 << level(away),
    }
}

/// Bruit lisse de −1 à 1, pour les grandes taches de couleur.
fn blotch(p: Vec2) -> f32 {
    let wave =
        |x: f32, y: f32| (x + 1.7 * (y * 0.63).sin()).sin() * (y + 1.3 * (x * 0.41).sin()).cos();
    0.6 * wave(p.x * 0.9, p.y * 0.8) + 0.4 * wave(p.x * 2.3 + 5.0, p.y * 2.7)
}

/// Maillage d'un morceau, depuis le coin du sol : deux morceaux voisins ont au bit près les mêmes
/// sommets sur leur bord, sans fente entre eux. `None` : rien n'y est posé.
fn mesh(bed: &Bed, opened: &Opened<'_>, piece: IVec2, step: i32) -> Option<MeshData> {
    let from = piece * PIECE;
    let to = (from + PIECE).min(bed.size() - 1);
    let cell = bed.cell();
    let across = |span: i32| (span + step - 1) / step + 1;
    let count = IVec2::new(across(to.x - from.x), across(to.y - from.y));
    let column = |x: i32, z: i32| (from + IVec2::new(x, z) * step).min(to);
    let bare = |c: IVec2| is_bare(bed, c);
    let top = |c: IVec2| {
        let c = c.clamp(IVec2::ZERO, bed.size() - 1);
        let lower = if bare(c) { UNDER } else { 0.0 };
        bed.top(c).unwrap_or(0.0) - lower
    };
    // Une neige tient en parois : colonne par colonne, leur crête ferait des dents de scie. L'image
    // les adoucit ; le sol du serveur, lui, ne change pas.
    let snow = bed.kind() == SoilKind::Snow;
    let top = |c: IVec2| {
        let own = top(c);
        if !snow || bare(c.clamp(IVec2::ZERO, bed.size() - 1)) {
            return own;
        }
        let near = [IVec2::X, IVec2::NEG_X, IVec2::Y, IVec2::NEG_Y].map(|d| top(c + d));
        let steep = near.iter().map(|h| (h - own).abs()).fold(0.0, f32::max) / cell;
        let share = ((steep - 0.5) / 1.0).clamp(0.0, 1.0);
        if share <= 0.0 {
            return own;
        }
        let far = [(1, 1), (-1, 1), (1, -1), (-1, -1)].map(|(x, z)| top(c + IVec2::new(x, z)));
        let even = 0.25 * own + 0.125 * near.iter().sum::<f32>() + 0.0625 * far.iter().sum::<f32>();
        own + (even - own) * share
    };
    // Plus bas là où des grains prennent la place ; la lumière reste celle de la vraie surface.
    let shown = |c: IVec2| {
        let dug = opened.at(c);
        let deep = || bed.stack(c).map_or(0.0, |s| s.deep()) + UNDER;
        if dug > 0.0 {
            top(c) - dug.min(deep())
        } else {
            top(c)
        }
    };
    // Sur une paroi raide, l'image suit la pente au lieu de s'étirer vers le bas : elle glisse de
    // ce que la colonne dépasse de ses voisines, le long de la pente d'ensemble.
    let skin = |c: IVec2| {
        let wide = (0.2 / cell).round().max(step as f32) as i32;
        let [e, w, s, n] =
            [IVec2::X, IVec2::NEG_X, IVec2::Y, IVec2::NEG_Y].map(|d| top(c + d * wide));
        let slope = Vec2::new(e - w, s - n) / (2.0 * wide as f32 * cell);
        let above = top(c) - 0.25 * (e + w + s + n);
        let lean = slope / (1.0 + slope.length_squared()).sqrt();
        c.as_vec2() * cell + lean * above
    };
    let kind = bed.kind();
    let vertex = |c: IVec2, lower: f32| {
        let all = c.as_vec2() * cell;
        let slope = Vec2::new(
            top(c + IVec2::X * step) - top(c - IVec2::X * step),
            top(c + IVec2::Y * step) - top(c - IVec2::Y * step),
        ) / (2.0 * step as f32 * cell);
        let normal = Vec3::new(-slope.x, 1.0, -slope.y).normalize();
        let place = Vertex3d {
            position: [all.x, shown(c) - lower, all.y],
            normal: normal.to_array(),
            uv: (skin(c) / PATCH).to_array(),
        };
        let s = bed.stack(c);
        let tight = s.map_or(0.0, |s| (f32::from(s.tight) - 1000.0) / 1750.0);
        let pressed = s.map_or(0.0, |s| (f32::from(s.sunk) * 2e-3).min(1.0));
        let shade = match kind {
            // Une neige tassée renvoie moins de lumière, et un peu plus bleue.
            SoilKind::Snow => {
                let t = tight.clamp(0.0, 1.0);
                [1.0 - 0.16 * t, 1.0 - 0.12 * t, 1.0 - 0.06 * t]
            }
            // Le sable retourné ou pressé montre des grains plus sombres.
            SoilKind::Sand => [1.0 - 0.10 * pressed; 3],
            SoilKind::Mud => [1.0 - 0.15 * pressed; 3],
        };
        let tone = 0.95 + 0.05 * blotch(all);
        let [r, g, b] = shade.map(|v| v * tone);
        let tangent = Vec3::new(1.0, slope.x, 0.0).normalize();
        let more = DetailVertex::new(tangent, -1.0, [r, g, b, 1.0], [0.0; 2]);
        (place, more)
    };
    let (mut vertices, mut detail): (Vec<_>, Vec<_>) = (0..count.y)
        .flat_map(|z| (0..count.x).map(move |x| (x, z)))
        .map(|(x, z)| vertex(column(x, z), 0.0))
        .unzip();
    let mut indices = Vec::new();
    let row = count.x as u32;
    for z in 0..count.y - 1 {
        for x in 0..count.x - 1 {
            let corners = [(x, z), (x + 1, z), (x, z + 1), (x + 1, z + 1)];
            if corners.iter().all(|(x, z)| bare(column(*x, *z))) {
                continue;
            }
            let a = x as u32 + z as u32 * row;
            // La diagonale suit le pli : une crête reste une ligne nette.
            let h = |(x, z): (i32, i32)| shown(column(x, z));
            let folded =
                (h(corners[0]) - h(corners[3])).abs() < (h(corners[1]) - h(corners[2])).abs();
            if folded {
                indices.extend([a, a + row, a + row + 1, a, a + row + 1, a + 1]);
            } else {
                indices.extend([a, a + row, a + 1, a + 1, a + row, a + row + 1]);
            }
        }
    }
    if indices.is_empty() {
        return None;
    }
    // Jupe : cache la fente entre deux morceaux de finesses différentes.
    let deep = 0.5 * step as f32 * cell;
    // Elle s'écarte un peu : le coin commun à quatre morceaux ne laisse pas voir au travers.
    let flare = 0.25 * step as f32 * cell;
    let outward = |i: i32, last: i32| f32::from(i8::from(i == last) - i8::from(i == 0));
    let mut skirt = |along: &mut dyn Iterator<Item = (i32, i32)>, flip: bool| {
        let mut last: Option<(u32, u32, bool)> = None;
        for (x, z) in along {
            let upper = x as u32 + z as u32 * row;
            let c = column(x, z);
            let lower = vertices.len() as u32;
            let (mut place, more) = vertex(c, deep);
            // Aux coins, en biais : deux jupes s'y rejoignent.
            place.position[0] += outward(x, count.x - 1) * flare;
            place.position[2] += outward(z, count.y - 1) * flare;
            vertices.push(place);
            detail.push(more);
            let empty = bare(c);
            if let Some((u, l, e)) = last
                && !(e && empty)
            {
                if flip {
                    indices.extend([u, l, upper, upper, l, lower]);
                } else {
                    indices.extend([u, upper, l, upper, lower, l]);
                }
            }
            last = Some((upper, lower, empty));
        }
    };
    skirt(&mut (0..count.x).map(|x| (x, 0)), true);
    skirt(&mut (0..count.x).map(|x| (x, count.y - 1)), false);
    skirt(&mut (0..count.y).map(|z| (0, z)), false);
    skirt(&mut (0..count.y).map(|z| (count.x - 1, z)), true);
    Some(MeshData {
        name: "sol meuble".to_owned(),
        vertices,
        indices,
        material: 0,
        skin: Vec::new(),
        morph_targets: Vec::new(),
        detail,
    })
}

fn model(mesh: MeshData, kind: SoilKind, images: Vec<ImageData>) -> ModelData {
    let map = |image: usize| {
        Some(TextureMap {
            image,
            place: UvPlace::default(),
        })
    };
    ModelData {
        notes: Vec::new(),
        lods: Vec::new(),
        origin: "sol meuble".to_owned(),
        meshes: vec![mesh],
        materials: vec![MaterialData {
            name: kind.name().to_owned(),
            base_color: [1.0; 4],
            base_color_texture: Some(0),
            roughness: 1.0,
            maps: MaterialMaps {
                normal: map(1),
                surface: map(2),
                has_roughness: true,
                occlusion: 1.0,
                ..MaterialMaps::default()
            },
            ..MaterialData::default()
        }],
        images,
        skeleton: Skeleton::default(),
    }
}

/// Petit carré caché qui porte les images d'une matière.
pub(crate) fn sample(kind: SoilKind) -> Result<ModelData> {
    let mut bed = Bed::new(kind, 0.1, IVec2::splat(2));
    for i in 0..4 {
        bed.lay(IVec2::new(i % 2, i / 2), 0.1);
    }
    let mesh = mesh(&bed, &Opened::NONE, IVec2::ZERO, 1).context("échantillon de sol vide")?;
    Ok(model(mesh, kind, images(kind)?))
}

/// Bruit qui se raccorde sur `period` cases.
fn noise(p: Vec2, period: i32, seed: u32) -> f32 {
    let base = p.floor();
    let f = p - base;
    let f = f * f * (Vec2::splat(3.0) - 2.0 * f);
    let value = |dx: i32, dz: i32| {
        let c = (base.as_ivec2() + IVec2::new(dx, dz)).rem_euclid(IVec2::splat(period));
        let mut h = (c.x as u32)
            .wrapping_mul(0x9E37_79B1)
            .wrapping_add((c.y as u32).wrapping_mul(0x85EB_CA77))
            .wrapping_add(seed.wrapping_mul(0xC2B2_AE3D));
        h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
        h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
        ((h ^ (h >> 15)) & 0xffff) as f32 / 65535.0
    };
    let (a, b) = (value(0, 0), value(1, 0));
    let (c, d) = (value(0, 1), value(1, 1));
    (a + (b - a) * f.x) * (1.0 - f.y) + (c + (d - c) * f.x) * f.y
}

/// Couleur, relief et rugosité d'une matière. La part de lumière renvoyée est celle qu'on mesure :
/// 0,35 à 0,4 pour un sable sec, 0,85 à 0,9 pour une neige fraîche, 0,1 pour une boue.
fn images(kind: SoilKind) -> Result<Vec<ImageData>> {
    let n = PIXELS;
    let at = |x: usize, y: usize, period: i32, seed: u32| {
        noise(
            Vec2::new(x as f32, y as f32) * period as f32 / n as f32,
            period,
            seed,
        )
    };
    // Hauteur (m) : grains, puis petites bosses.
    let layers: &[(i32, f32)] = match kind {
        SoilKind::Sand => &[(512, 0.0011), (200, 0.0013), (40, 0.0022), (9, 0.004)],
        SoilKind::Snow => &[(512, 0.0006), (160, 0.0012), (34, 0.003), (8, 0.008)],
        SoilKind::Mud => &[(300, 0.0006), (90, 0.0015), (26, 0.005), (7, 0.011)],
    };
    let rows: Vec<usize> = (0..n).collect();
    let height: Vec<f32> = se_core::par_map(&rows, 16, |_, y| {
        (0..n)
            .map(|x| {
                let sum = layers.iter().enumerate();
                sum.map(|(i, (period, high))| at(x, *y, *period, i as u32 + 1) * high)
                    .sum()
            })
            .collect::<Vec<f32>>()
    })
    .concat();
    let h = |x: usize, y: usize| height[(x % n) + (y % n) * n];
    let pixel = PATCH / n as f32;
    let to_byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let srgb = |v: f32| to_byte(v.max(0.0).powf(1.0 / 2.2));
    let (mut color, mut normal, mut surface) = (Vec::new(), Vec::new(), Vec::new());
    for y in 0..n {
        for x in 0..n {
            let grain = at(x, y, 512, 1) - 0.5;
            let spot = at(x, y, 512, 11);
            let wide = at(x, y, 7, 5) - 0.5;
            let [r, g, b] = match kind {
                SoilKind::Sand => {
                    // Quartz clair, quelques grains rouges ou noirs.
                    let dark = if spot > 0.93 { 0.55 } else { 1.0 };
                    let v = (1.0 + 0.45 * grain + 0.10 * wide) * dark;
                    [0.50 * v, 0.37 * v, 0.225 * v * (1.0 - 0.2 * wide)]
                }
                SoilKind::Snow => {
                    let v = 1.0 + 0.05 * grain + 0.02 * wide;
                    [0.86 * v, 0.88 * v, 0.91 * v]
                }
                SoilKind::Mud => {
                    let v = 1.0 + 0.35 * grain + 0.35 * wide;
                    [0.115 * v, 0.078 * v, 0.048 * v]
                }
            };
            color.extend([srgb(r), srgb(g), srgb(b), 255]);
            let slope = Vec2::new(h(x + 1, y) - h(x + n - 1, y), h(x, y + 1) - h(x, y + n - 1))
                / (2.0 * pixel);
            let v = Vec3::new(-slope.x, slope.y, 1.0).normalize() * 0.5 + 0.5;
            normal.extend([to_byte(v.x), to_byte(v.y), to_byte(v.z), 255]);
            let rough = match kind {
                SoilKind::Sand => 0.95,
                // Un cristal sur cent fait miroir.
                SoilKind::Snow if spot > 0.99 => 0.25,
                SoilKind::Snow => 0.88,
                // Les creux gardent l'eau.
                SoilKind::Mud => 0.35 + 0.5 * (at(x, y, 7, 4) - 0.25).clamp(0.0, 1.0),
            };
            let shade = 1.0 - 0.35 * (0.5 - at(x, y, layers[2].0, 3)).max(0.0);
            surface.extend([to_byte(shade), to_byte(rough), 0, 255]);
        }
    }
    [color, normal, surface]
        .into_iter()
        .map(|rgba| Ok(ImageData::from_rgba(n as u32, n as u32, rgba)?))
        .collect()
}

/// Une matière de `se_grains`, telle que la carte graphique la calcule.
#[must_use]
pub fn gpu_matter(matter: &Matter) -> GrainMatter {
    let law = match matter.nature {
        Nature::Dry { slope, rush, size } => GrainLaw::Dry { slope, rush, size },
        Nature::Snow {
            critical,
            crush,
            harden,
            tension,
            tear,
        } => GrainLaw::Snow {
            critical,
            crush,
            harden,
            tension,
            tear,
        },
        // Seules des pâtes de Bingham (exposant 1) existent aujourd'hui.
        Nature::Paste {
            yield_stress,
            consistency,
            ..
        } => GrainLaw::Paste {
            yield_stress,
            viscosity: consistency,
        },
    };
    GrainMatter {
        density: matter.density,
        bulk: matter.bulk,
        shear: matter.shear,
        law,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_is_closed_and_coarser_far_away() {
        let mut bed = Bed::new(SoilKind::Sand, 0.1, IVec2::splat(65));
        for z in 0..65 {
            for x in 0..65 {
                bed.lay(IVec2::new(x, z), 0.3);
            }
        }
        let fine = mesh(&bed, &Opened::NONE, IVec2::ZERO, 1).map(|m| m.indices.len());
        let coarse = mesh(&bed, &Opened::NONE, IVec2::ONE, 4).map(|m| m.indices.len());
        // 32 × 32 cases, puis 8 × 8, et quatre jupes.
        assert_eq!(fine, Some((32 * 32 + 4 * 32) * 6));
        assert_eq!(coarse, Some((8 * 8 + 4 * 8) * 6));
        assert!((1..4).all(|i| coarseness(8.5 * f32::from(1u8 << i), None) == 1 << i));
        let empty = Bed::new(SoilKind::Sand, 0.1, IVec2::splat(33));
        assert!(mesh(&empty, &Opened::NONE, IVec2::ZERO, 1).is_none());
    }

    #[test]
    fn images_repeat_without_a_seam() {
        for x in 0..20 {
            let p = Vec2::new(x as f32 * 0.37, 0.0);
            let there = p + Vec2::new(0.0, 7.0);
            assert!((noise(p, 7, 3) - noise(there, 7, 3)).abs() < 1e-5);
        }
    }
}
