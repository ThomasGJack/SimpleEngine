//! Sols meubles de la scène : relief posé sur le décor, objets et personnages qui s'y enfoncent.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use glam::{DVec3, IVec2, Vec2, Vec3};
use se_core::{Engine, FixedStep};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::{QueryState, With};
use se_ecs::resource::Resource;
use se_ecs::schedule::IntoScheduleConfigs;
use se_ecs::world::World;
use se_ecs::{LooseGround, Transform3d};
use se_physics::{
    CharacterController, CollisionLayer, CollisionMask, NearSolid, Physics3d, QueryFilter3d,
    StaticCollider3d, StaticShape3d,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::bed::{Bed, Stack, TILE};
use crate::soil::{Footing, Soil};

const GRAVITY: f32 = 9.81;
/// Côté d'un morceau solide (colonnes).
const PIECE: i32 = 32;
/// Morceaux solides refaits par tick et par sol, au plus.
const REBUILT: usize = 24;
/// Une colonne vide passe sous le décor (m).
const UNDER: f32 = 0.05;
/// Enfoncement le plus rapide d'un objet (m par tick).
const PLUNGE: f32 = 0.04;
/// Pied d'un adulte : demi-longueur et demi-largeur (m), écart entre les deux pieds, longueur
/// d'un pas, masse (kg) et pointe d'effort de la marche.
const SHOE: Vec2 = Vec2::new(0.14, 0.05);
const APART: f32 = 0.1;
const STRIDE: f32 = 0.72;
const WALKER: f32 = 80.0;
const HEEL: f32 = 1.15;
/// Enfoncement à partir duquel la jambe entière fait son trou (m).
const LEG: f32 = 0.06;

/// État d'un sol meuble pendant la partie : son relief, et où il est posé. Créé tout seul pour
/// chaque [`LooseGround`] ; enregistré avec la partie.
#[derive(Component, Debug, Clone, PartialEq)]
pub struct GroundBed {
    /// Relief.
    pub bed: Bed,
    /// Place exacte de la colonne (0, 0) ; les hauteurs se comptent depuis `y`.
    pub corner: DVec3,
    made_of: LooseGround,
}

impl GroundBed {
    /// Relief de départ de `ground`, sur un fond plat.
    #[must_use]
    pub fn new(ground: &LooseGround, at: DVec3) -> Self {
        let cell = ground.cell.clamp(0.02, 2.0);
        let size = Vec2::from(ground.size).max(Vec2::splat(cell));
        let count = (size / cell).round().as_ivec2() + 1;
        let mut bed = Bed::new(ground.soil, cell, count);
        let count = bed.size();
        let half = (count - 1).as_vec2() * bed.cell() * 0.5;
        let talus = Soil::of(ground.soil).talus.max(0.05);
        for z in 0..count.y {
            for x in 0..count.x {
                let c = IVec2::new(x, z);
                let p = c.as_vec2() * bed.cell() - half;
                let hills: f32 = ground.mounds.iter().map(|m| rise(m, p)).sum();
                // Le bord finit en pente plutôt qu'en marche.
                let edge = (half - p.abs()).min_element() * talus;
                bed.lay(c, (ground.depth + hills).min(edge + 0.002).max(0.0));
            }
        }
        Self {
            bed,
            corner: at - DVec3::new(half.x.into(), 0.0, half.y.into()),
            made_of: ground.clone(),
        }
    }

    /// Point `p` du monde, dans le repère du relief.
    #[must_use]
    pub fn local(&self, p: DVec3) -> Vec2 {
        let d = p - self.corner;
        Vec2::new(d.x as f32, d.z as f32)
    }

    /// Altitude de la surface à la verticale de `p`.
    #[must_use]
    pub fn height(&self, p: DVec3) -> Option<f64> {
        let h = self.bed.height(self.local(p))?;
        Some(self.corner.y + f64::from(h))
    }

    /// Ce qu'une roue ou un pied posé en `p` trouve sous lui.
    #[must_use]
    pub fn footing(&self, p: DVec3) -> Option<Footing> {
        let top = self.height(p)?;
        // Sur un pont ou dans un trou plus bas, ce n'est pas ce sol qui porte.
        ((top - p.y).abs() < 0.6)
            .then(|| self.bed.footing(self.local(p)))
            .flatten()
    }

    /// Bas et haut de l'étendue dans le monde.
    fn bounds(&self) -> (Vec3, Vec3) {
        let size = (self.bed.size() - 1).as_vec2() * self.bed.cell();
        let low = self.corner.as_vec3();
        (
            low - Vec3::Y * 50.0,
            low + Vec3::new(size.x, 50.0, size.y),
        )
    }
}

/// Hauteur ajoutée en `p` par une bosse : ronde au sommet, douce au pied.
fn rise(m: &se_ecs::Mound, p: Vec2) -> f32 {
    let (sin, cos) = m.yaw.to_radians().sin_cos();
    let d = p - Vec2::from(m.at);
    let d = Vec2::new(d.x * cos - d.y * sin, d.x * sin + d.y * cos);
    let far = (d / Vec2::from(m.radius).max(Vec2::splat(0.01))).length();
    if far >= 1.0 {
        return 0.0;
    }
    m.height * 0.5 * (1.0 + (far * std::f32::consts::PI).cos())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    ground: LooseGround,
    corner: DVec3,
    /// Colonnes (matière, tassement, enfoncement), puis fonds : `zstd` puis base64.
    stacks: String,
}

/// Octets d'une colonne enregistrée.
const STACK: usize = 12;

impl Serialize for GroundBed {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::Error;
        let size = self.bed.size();
        let mut raw = Vec::with_capacity((size.x * size.y) as usize * STACK);
        for c in columns(size) {
            let (Some(s), Some(floor)) = (self.bed.stack(c), self.bed.floor(c)) else {
                continue;
            };
            raw.extend_from_slice(&s.mass.to_le_bytes());
            raw.extend_from_slice(&s.tight.to_le_bytes());
            raw.extend_from_slice(&s.sunk.to_le_bytes());
            raw.extend_from_slice(&floor.to_le_bytes());
        }
        let packed = zstd::bulk::compress(&raw, 3).map_err(S::Error::custom)?;
        Saved {
            ground: self.made_of.clone(),
            corner: self.corner,
            stacks: STANDARD.encode(packed),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for GroundBed {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let saved = Saved::deserialize(deserializer)?;
        let mut out = Self::new(&saved.ground, saved.corner);
        if !saved.corner.is_finite() {
            return Err(D::Error::custom("sol meuble : place invalide"));
        }
        out.corner = saved.corner;
        let size = out.bed.size();
        let limit = (size.x * size.y) as usize * STACK;
        let packed = STANDARD.decode(&saved.stacks).map_err(D::Error::custom)?;
        let raw = zstd::bulk::decompress(&packed, limit).map_err(D::Error::custom)?;
        if raw.len() != limit {
            return Err(D::Error::custom(format!(
                "sol meuble : {} octets au lieu de {limit}",
                raw.len()
            )));
        }
        let mut floors = Vec::with_capacity(limit / STACK);
        for (c, b) in columns(size).zip(raw.as_chunks::<STACK>().0) {
            let stack = Stack {
                mass: u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                tight: u16::from_le_bytes([b[4], b[5]]),
                sunk: u16::from_le_bytes([b[6], b[7]]),
            };
            out.bed.set(c, stack);
            floors.push(f32::from_le_bytes([b[8], b[9], b[10], b[11]]));
        }
        out.bed
            .set_floor(|c| floors[(c.x + c.y * size.x) as usize]);
        Ok(out)
    }
}

/// Colonnes d'un sol, ligne par ligne.
pub(crate) fn columns(size: IVec2) -> impl Iterator<Item = IVec2> {
    (0..size.y).flat_map(move |z| (0..size.x).map(move |x| IVec2::new(x, z)))
}

/// Ce qui n'a pas besoin d'être enregistré : décor lu, morceaux solides posés, pieds suivis.
#[derive(Resource, Default)]
struct Upkeep {
    beds: Vec<Kept>,
    feet: Vec<Feet>,
    tick: u64,
}

struct Kept {
    entity: Entity,
    /// Révision du décor quand le fond a été lu, et la nôtre dedans.
    scenery: Option<u64>,
    /// Révision du relief dans chaque morceau solide.
    pieces: Vec<u64>,
}

struct Feet {
    entity: Entity,
    last: DVec3,
    walked: f32,
    left: bool,
    /// A déjà marqué ses deux pieds à l'arrêt.
    stood: bool,
}

/// Installe les sols meubles : à appeler une fois par moteur, avant la physique.
pub fn install_loose_ground(engine: &mut Engine) {
    let _ = engine.registry.register::<GroundBed>("GroundBed");
    engine.world.init_resource::<Upkeep>();
    engine.add_fixed_systems(loose_ground_step.before(se_physics::physics3d_step));
}

/// Système exclusif : un pas de tous les sols meubles. Un monde sans sol meuble ne coûte rien.
pub fn loose_ground_step(world: &mut World, any: &mut QueryState<(), With<LooseGround>>) {
    let none = any.query(world).is_empty();
    let mut upkeep = world.remove_resource::<Upkeep>().unwrap_or_default();
    if none && upkeep.beds.is_empty() {
        world.insert_resource(upkeep);
        return;
    }
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let mut physics = world.remove_resource::<Physics3d>().unwrap_or_default();
    upkeep.tick += 1;
    let mut found = world.query::<(Entity, &LooseGround, &Transform3d)>();
    let mut grounds: Vec<(Entity, LooseGround, DVec3)> = found
        .iter(world)
        .map(|(e, g, t)| (e, g.clone(), t.position()))
        .collect();
    grounds.sort_by_key(|g| g.0);
    let gone: Vec<Entity> = (upkeep.beds.iter().map(|k| k.entity))
        .filter(|e| grounds.binary_search_by_key(e, |g| g.0).is_err())
        .collect();
    for entity in gone {
        physics.remove_statics(entity);
        upkeep.beds.retain(|k| k.entity != entity);
        if let Ok(mut e) = world.get_entity_mut(entity) {
            e.remove::<GroundBed>();
        }
    }
    let walkers = walkers(world);
    for (entity, ground, at) in grounds {
        let known = world.entity_mut(entity).take::<GroundBed>();
        let same = |b: &GroundBed| {
            let fresh = b.made_of == ground;
            let half = (b.bed.size() - 1).as_vec2() * b.bed.cell() * 0.5;
            let from = at - DVec3::new(half.x.into(), 0.0, half.y.into());
            fresh && from.distance_squared(b.corner) < 1e-6
        };
        let mut bed = match known.filter(same) {
            Some(bed) => bed,
            None => {
                upkeep.beds.retain(|k| k.entity != entity);
                physics.remove_statics(entity);
                GroundBed::new(&ground, at)
            }
        };
        let at = upkeep.beds.iter().position(|k| k.entity == entity);
        let at = at.unwrap_or_else(|| {
            upkeep.beds.push(Kept {
                entity,
                scenery: None,
                pieces: Vec::new(),
            });
            upkeep.beds.len() - 1
        });
        let kept = &mut upkeep.beds[at];
        read_floor(&mut bed, kept, &physics, upkeep.tick);
        press_bodies(&mut bed, kept.entity, &physics, dt);
        press_feet(&mut bed, &walkers, &mut upkeep.feet);
        bed.bed.settle(dt);
        solidify(&bed, kept, &mut physics);
        world.entity_mut(entity).insert(bed);
    }
    upkeep
        .feet
        .retain(|f| walkers.binary_search_by_key(&f.entity, |w| w.0).is_ok());
    world.insert_resource(physics);
    world.insert_resource(upkeep);
}

/// Relève le décor sous un sol, quand il a changé.
fn read_floor(bed: &mut GroundBed, kept: &mut Kept, physics: &Physics3d, tick: u64) {
    let now = physics.scenery_revision();
    if kept.scenery == Some(now) || (kept.scenery.is_some() && !tick.is_multiple_of(10)) {
        return;
    }
    kept.scenery = Some(now);
    let origin = se_ecs::local_origin(bed.corner);
    let corner = (bed.corner - origin).as_vec3();
    let filter = |layers| QueryFilter3d {
        layers,
        fixed_only: true,
        exclude: Some(kept.entity),
        origin,
    };
    let land = filter(CollisionMask::of(&[CollisionLayer::Terrain]));
    let slab = filter(CollisionMask::of(&[
        CollisionLayer::Object,
        CollisionLayer::Building,
    ]));
    let deepest = bed.made_of.depth + 0.5;
    let size = bed.bed.size();
    let rows: Vec<i32> = (0..size.y).collect();
    let cell = bed.bed.cell();
    let floors = se_core::par_map(&rows, 4, |_, z| {
        (0..size.x)
            .map(|x| {
                let p = corner + Vec3::new(x as f32, 0.0, *z as f32) * cell;
                let terrain = physics
                    .ground_below(p + Vec3::Y * 200.0, 400.0, &land)
                    .map(|h| h.point.y);
                let floor = terrain.or_else(|| {
                    physics
                        .ground_below(p + Vec3::Y * 0.5, 0.5 + deepest, &slab)
                        .map(|h| h.point.y)
                });
                floor.map_or(0.0, |y| y - corner.y)
            })
            .collect::<Vec<f32>>()
    });
    let changed = columns(size)
        .any(|c| (bed.bed.floor(c).unwrap_or(0.0) - floors[c.y as usize][c.x as usize]).abs() > 1e-3);
    if changed {
        bed.bed
            .set_floor(|c| floors[c.y as usize][c.x as usize]);
    }
}

/// Refait les morceaux solides dont le relief a changé.
fn solidify(bed: &GroundBed, kept: &mut Kept, physics: &mut Physics3d) {
    let relief = &bed.bed;
    let size = relief.size();
    let pieces = (size - 1 + PIECE - 1) / PIECE;
    kept.pieces.resize((pieces.x * pieces.y) as usize, u64::MAX);
    let mut left = REBUILT;
    let fresh = kept.pieces.contains(&u64::MAX);
    let mut built = false;
    for piece in columns(pieces) {
        let slot = (piece.x + piece.y * pieces.x) as usize;
        let from = piece * PIECE;
        let to = (from + PIECE).min(size - 1);
        // Un point du bord appartient aux deux morceaux qui se touchent.
        let newest = columns(to / TILE - from / TILE + 1)
            .map(|t| relief.tile_revision(from / TILE + t))
            .max()
            .unwrap_or(0);
        if kept.pieces[slot] == newest || (left == 0 && !fresh) {
            continue;
        }
        left = left.saturating_sub(1);
        kept.pieces[slot] = newest;
        built = true;
        let count = to - from + 1;
        let (mut heights, mut holes) = (Vec::new(), Vec::new());
        for c in columns(count) {
            let c = from + c;
            let empty = is_bare(relief, c);
            let top = relief.top(c).unwrap_or(0.0);
            heights.push(if empty { top - UNDER } else { top });
        }
        for c in columns(count - 1) {
            let c = from + c;
            let corners = [IVec2::ZERO, IVec2::X, IVec2::Y, IVec2::ONE];
            holes.push(corners.iter().all(|s| is_bare(relief, c + *s)));
        }
        if holes.iter().all(|h| *h) {
            physics.remove_static(kept.entity, slot as u64);
            continue;
        }
        let span = (to - from).as_vec2() * relief.cell();
        let middle = from.as_vec2() * relief.cell() + span * 0.5;
        let collider = StaticCollider3d {
            friction: Soil::of(relief.kind()).friction.max(0.3),
            ..StaticCollider3d::new(
                StaticShape3d::Heightfield {
                    heights,
                    columns: count.x as usize,
                    rows: count.y as usize,
                    size: span.to_array(),
                    holes,
                },
                bed.corner + DVec3::new(middle.x.into(), 0.0, middle.y.into()),
                CollisionLayer::Terrain,
            )
        };
        if let Err(e) = physics.insert_static(kept.entity, slot as u64, &collider) {
            eprintln!("sol meuble : {e}");
        }
    }
    if built && kept.scenery.is_some() {
        // Nos propres morceaux ne changent pas le décor dessous.
        kept.scenery = Some(physics.scenery_revision());
    }
}

/// Colonne sans matière : le décor dessous reprend la main.
#[must_use]
pub fn is_bare(bed: &Bed, c: IVec2) -> bool {
    bed.stack(c).is_none_or(|s| s.deep() < 0.003)
}

/// Dessous d'un solide au-dessus de `p`, entre deux altitudes.
fn underside(solid: &NearSolid, p: Vec3, reach: f32) -> Option<f32> {
    let from = p - Vec3::Y * 0.5;
    let to = p + Vec3::Y * reach;
    let (part, _) = solid.crossing(from, to, 0.0)?;
    Some(from.y + (to.y - from.y) * part)
}

/// Objets posés ou tombés sur le sol : ils s'y enfoncent jusqu'à ce qu'il les porte.
fn press_bodies(bed: &mut GroundBed, own: Entity, physics: &Physics3d, dt: f32) {
    let soil = Soil::of(bed.bed.kind());
    let (low, high) = bed.bounds();
    let filter = QueryFilter3d {
        exclude: Some(own),
        ..QueryFilter3d::default()
    };
    let cell = bed.bed.cell();
    for solid in physics.solids_near(low, high, &filter) {
        if !solid.dynamic {
            continue;
        }
        let Some(mass) = physics.mass_of(solid.entity) else {
            continue;
        };
        let (from, to) = solid.bounds();
        let place = |p: Vec3| bed.local(p.as_dvec3());
        let (a, b) = (place(from), place(to));
        let Some(top) = bed.height((0.5 * (from + to)).as_dvec3()) else {
            continue;
        };
        if f64::from(from.y) > top + 1.0 {
            continue;
        }
        // Dessous de l'objet, colonne par colonne.
        let first = bed.bed.column(a).max(IVec2::ZERO);
        let last = bed.bed.column(b).min(bed.bed.size() - 1);
        if last.cmplt(first).any() {
            continue;
        }
        let count = last - first + 1;
        let mut under = vec![None; (count.x * count.y) as usize];
        let (mut touched, mut sunk) = (0.0f32, 0.0f32);
        for c in columns(count) {
            let at = first + c;
            let Some(height) = bed.bed.top(at) else {
                continue;
            };
            let flat = at.as_vec2() * cell;
            let world = (bed.corner + DVec3::new(flat.x.into(), height.into(), flat.y.into()))
                .as_vec3();
            let Some(bottom) = underside(&solid, world, 1.0) else {
                continue;
            };
            let gap = bottom - world.y;
            under[(c.x + c.y * count.x) as usize] = Some(height + gap);
            if gap < 0.02 {
                touched += 1.0;
                sunk += bed.bed.stack(at).map_or(0.0, |s| f32::from(s.sunk) * 1e-4);
            }
        }
        if touched == 0.0 {
            continue;
        }
        let area = touched * cell * cell;
        let fall = (-solid.velocity_at(0.5 * (from + to)).y).max(0.0);
        let load = mass * (GRAVITY + (fall - GRAVITY * dt).max(0.0) / dt);
        let want = soil.sink(load / area, area.sqrt());
        let deeper = (want - sunk / touched).min(PLUNGE.max(fall * dt));
        if deeper < 2e-3 {
            continue;
        }
        bed.bed.press(a, b, |p| {
            let c = (p / cell).round().as_ivec2() - first;
            let inside = c.cmpge(IVec2::ZERO).all() && c.cmplt(count).all();
            let bottom = inside.then(|| under[(c.x + c.y * count.x) as usize])??;
            Some(bottom - deeper)
        });
    }
}

/// Personnage qui marche : pieds et vitesse.
type Walker = (Entity, DVec3, Vec3, bool);

fn walkers(world: &mut World) -> Vec<Walker> {
    let mut query = world.query::<(Entity, &Transform3d, &CharacterController)>();
    let mut out: Vec<Walker> = query
        .iter(world)
        .map(|(e, t, c)| (e, t.position(), c.state.moving, c.state.grounded))
        .collect();
    out.sort_by_key(|w| w.0);
    out
}

/// Pas des personnages : une empreinte par pied, au rythme de la marche.
fn press_feet(bed: &mut GroundBed, walkers: &[Walker], feet: &mut Vec<Feet>) {
    for (entity, at, moving, grounded) in walkers {
        let slot = feet.iter().position(|f| f.entity == *entity);
        let slot = slot.unwrap_or_else(|| {
            feet.push(Feet {
                entity: *entity,
                last: *at,
                walked: 0.0,
                left: false,
                stood: false,
            });
            feet.len() - 1
        });
        let Some(top) = bed.height(*at) else { continue };
        let step = (*at - feet[slot].last).as_vec3().with_y(0.0).length();
        let f = &mut feet[slot];
        f.last = *at;
        if !grounded || (at.y - top).abs() > 0.4 {
            continue;
        }
        f.walked += step;
        let way = Vec2::new(moving.x, moving.z).normalize_or(Vec2::NEG_Y);
        let still = step < 0.005;
        let mut prints = Vec::new();
        if f.walked >= STRIDE {
            f.walked = 0.0;
            f.left = !f.left;
            prints.push(if f.left { APART } else { -APART });
        }
        if still && !f.stood {
            prints.extend([APART, -APART]);
        }
        f.stood = still;
        tread(bed, *at, way, &prints);
    }
}

/// Enfonce des pieds écartés de `prints` mètres autour de `at`, tournés vers `way`.
fn tread(bed: &mut GroundBed, at: DVec3, way: Vec2, prints: &[f32]) {
    let soil = Soil::of(bed.bed.kind());
    let area = 4.0 * SHOE.x * SHOE.y;
    let sink = soil.sink(WALKER * GRAVITY * HEEL / area, 2.0 * SHOE.y);
    for side in prints {
        let middle = bed.local(at) + way.perp() * *side;
        let Some(ground) = bed.bed.footing(middle) else {
            continue;
        };
        let whole = sink.min(soil.floor(ground.deep + ground.sunk));
        let depth = whole - ground.sunk;
        if depth < 2e-3 {
            continue;
        }
        let Some(top) = bed.bed.height(middle) else {
            continue;
        };
        // Une grille grossière garde au moins une colonne par pied.
        let shoe = SHOE.max(Vec2::splat(0.55 * bed.bed.cell()));
        let reach = Vec2::splat(shoe.length() + bed.bed.cell());
        let bottom = top - depth;
        bed.bed.press(middle - reach, middle + reach, |p| {
            let d = p - middle;
            let own = Vec2::new(d.dot(way), d.dot(way.perp())).abs() / shoe;
            (own.max_element() <= 1.0).then_some(bottom)
        });
        if whole > LEG {
            // Profonde : le corps suit la jambe.
            let center = bed.local(at);
            let radius = 0.25;
            let lower = top - 0.8 * depth;
            let reach = Vec2::splat(radius + bed.bed.cell());
            bed.bed.press(center - reach, center + reach, |p| {
                (p.distance(center) < radius).then_some(lower)
            });
        }
    }
}
