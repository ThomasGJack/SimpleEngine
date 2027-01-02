//! Sols meubles de la scène : relief posé sur le décor, objets et personnages qui s'y enfoncent.

use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use glam::{DVec2, DVec3, IVec2, Vec2, Vec3};
use se_core::{Engine, FixedStep};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::With;
use se_ecs::resource::Resource;
use se_ecs::schedule::IntoScheduleConfigs;
use se_ecs::world::World;
use se_ecs::{LooseGround, Transform3d};
use se_physics::{
    CharacterController, CollisionLayer, CollisionMask, NearSolid, Physics3d, QueryFilter3d,
    SOFT_PART, StaticCollider3d, StaticShape3d,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::bed::{Bed, Stack, TILE};
use crate::felt::{Felt, FeltBy, GroundFelt, flat_speed};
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
/// Surface d'une semelle (m²).
const SOLE: f32 = 4.0 * SHOE.x * SHOE.y;
/// Côté des carrés où l'allure des marcheurs est relevée (colonnes).
const QUARTER: i32 = 4;
/// Enfoncement le plus profond cherché pour un objet qui tombe (cm).
const DEEPEST: i32 = 60;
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
        // `Bed` borne la taille ; ici, un nombre démesuré ne déborde pas.
        let count = (size / cell).round().min(Vec2::splat(1e6)).as_ivec2() + 1;
        let mut bed = Bed::new(ground.soil, cell, count);
        let count = bed.size();
        let half = (count - 1).as_vec2() * bed.cell() * 0.5;
        for c in columns(count) {
            bed.lay(c, laid(ground, bed.cell(), count, c));
        }
        Self {
            bed,
            corner: at - DVec3::new(half.x.into(), 0.0, half.y.into()),
            made_of: ground.clone(),
        }
    }

    /// Réglages dont ce sol est parti.
    #[must_use]
    pub fn made_of(&self) -> &LooseGround {
        &self.made_of
    }

    /// Épaisseur de matière au départ, à la colonne `c`.
    #[must_use]
    pub fn first(&self, c: IVec2) -> f32 {
        laid(&self.made_of, self.bed.cell(), self.bed.size(), c)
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

    /// Pose ce sol sur le décor de `physics` : terrain, ou dalle juste dessous. `own` : l'entité
    /// de ce sol, qui ne se porte pas elle-même.
    pub fn lie_on(&mut self, physics: &Physics3d, own: Entity) {
        let origin = se_ecs::local_origin(self.corner);
        let corner = (self.corner - origin).as_vec3();
        let filter = |layers| QueryFilter3d {
            layers,
            fixed_only: true,
            exclude: Some(own),
            origin,
            hard_only: true,
        };
        let land = filter(CollisionMask::of(&[CollisionLayer::Terrain]));
        let slab = filter(CollisionMask::of(&[
            CollisionLayer::Object,
            CollisionLayer::Building,
        ]));
        let deepest = self.made_of.depth + 0.5;
        let size = self.bed.size();
        let rows: Vec<i32> = (0..size.y).collect();
        let cell = self.bed.cell();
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
        let changed = columns(size).any(|c| {
            (self.bed.floor(c).unwrap_or(0.0) - floors[c.y as usize][c.x as usize]).abs() > 1e-3
        });
        if changed {
            self.bed.set_floor(|c| floors[c.y as usize][c.x as usize]);
        }
    }

    /// Vrai si ce sol est parti de `ground`, posé en `at`.
    #[must_use]
    pub fn is_from(&self, ground: &LooseGround, at: DVec3) -> bool {
        let half = (self.bed.size() - 1).as_vec2() * self.bed.cell() * 0.5;
        let from = at - DVec3::new(half.x.into(), 0.0, half.y.into());
        self.made_of == *ground && from.distance_squared(self.corner) < 1e-6
    }

    /// Bas et haut de l'étendue dans le monde.
    fn bounds(&self) -> (Vec3, Vec3) {
        let size = (self.bed.size() - 1).as_vec2() * self.bed.cell();
        let low = self.corner.as_vec3();
        (low - Vec3::Y * 50.0, low + Vec3::new(size.x, 50.0, size.y))
    }
}

/// Épaisseur de matière que `ground` pose à la colonne `c`.
fn laid(ground: &LooseGround, cell: f32, count: IVec2, c: IVec2) -> f32 {
    let half = (count - 1).as_vec2() * cell * 0.5;
    let p = c.as_vec2() * cell - half;
    let hills: f32 = ground
        .mounds
        .iter()
        .map(|m| m.rise(p - Vec2::from(m.at)))
        .sum();
    // Le bord finit en pente plutôt qu'en marche.
    let edge = (half - p.abs()).min_element() * Soil::of(ground.soil).talus.max(0.05);
    (ground.depth + hills).min(edge + 0.002).max(0.0)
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
        out.bed.set_floor(|c| floors[(c.x + c.y * size.x) as usize]);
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
    /// Vitesse de chute de chaque objet au tick d'avant : le choc l'a déjà arrêté quand on le voit.
    falls: HashMap<Entity, f32>,
    tick: u64,
}

struct Kept {
    entity: Entity,
    /// Allure laissée aux marcheurs, et la révision du relief où elle a été lue.
    paces: (u64, Arc<Paces>),
    /// Révision du décor quand le fond a été lu, et la nôtre dedans.
    scenery: Option<u64>,
    /// Révision du relief dans chaque morceau solide.
    pieces: Vec<u64>,
}

/// Allure laissée aux marcheurs par petits carrés de `QUARTER` colonnes, en 255es.
#[derive(Clone, Default)]
struct Paces {
    corner: DVec3,
    step: f32,
    across: IVec2,
    shares: Vec<u8>,
    /// Surface au même endroit : qui passe dessus sur un pont n'est pas ralenti.
    tops: Vec<f32>,
    /// Révision de chaque carreau du relief à la lecture.
    read: Vec<u64>,
}

impl Paces {
    fn update(&mut self, bed: &GroundBed) {
        let relief = &bed.bed;
        let (tiles, per) = (relief.tiles(), TILE / QUARTER);
        self.corner = bed.corner;
        self.step = relief.cell() * QUARTER as f32;
        self.across = tiles * per;
        let count = (self.across.x * self.across.y) as usize;
        self.shares.resize(count, 255);
        self.tops.resize(count, f32::MIN);
        self.read.resize((tiles.x * tiles.y) as usize, u64::MAX);
        for (tile, read) in columns(tiles).zip(&mut self.read) {
            let now = relief.tile_revision(tile);
            if std::mem::replace(read, now) == now {
                continue;
            }
            for quarter in columns(IVec2::splat(per)) {
                let q = tile * per + quarter;
                let middle = (q * QUARTER + QUARTER / 2).as_vec2() * relief.cell();
                let pace = relief.footing(middle).map_or(1.0, |f| {
                    f.pace(WALKER * GRAVITY * HEEL / SOLE, 2.0 * SHOE.y)
                });
                let slot = (q.x + q.y * self.across.x) as usize;
                self.shares[slot] = (pace * 255.0).round() as u8;
                self.tops[slot] = relief.height(middle).unwrap_or(f32::MIN);
            }
        }
    }

    /// `None` hors du sol, ou loin au-dessus et au-dessous.
    fn at(&self, p: DVec3) -> Option<f32> {
        let d = p - self.corner;
        let q = (DVec2::new(d.x, d.z) / f64::from(self.step)).floor();
        let q = q.as_ivec2();
        let inside = q.cmpge(IVec2::ZERO).all() && q.cmplt(self.across).all();
        if !inside {
            return None;
        }
        let slot = (q.x + q.y * self.across.x) as usize;
        let (share, top) = (*self.shares.get(slot)?, *self.tops.get(slot)?);
        ((d.y - f64::from(top)).abs() < 0.6).then(|| f32::from(share) / 255.0)
    }
}

struct Feet {
    entity: Entity,
    last: DVec3,
    walked: f32,
    left: bool,
    /// A déjà marqué ses deux pieds à l'arrêt.
    stood: bool,
    /// Enfoncement du dernier pied posé (m).
    sunk: f32,
}

/// Installe les sols meubles : à appeler une fois par moteur, avant la physique.
pub fn install_loose_ground(engine: &mut Engine) {
    let _ = engine.registry.register::<GroundBed>("GroundBed");
    engine.world.init_resource::<Upkeep>();
    engine.world.init_resource::<GroundFelt>();
    engine.add_fixed_systems(loose_ground_step.before(se_physics::physics3d_step));
}

/// Système exclusif : un pas de tous les sols meubles. Un monde sans sol meuble ne coûte rien.
pub fn loose_ground_step(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    keep_beds(world, Some(dt));
}

/// Tient les reliefs à jour. `live` : durée du pas de la partie qui décide (le serveur) ; `None` :
/// miroir d'un joueur, qui ne creuse rien de lui-même.
pub(crate) fn keep_beds(world: &mut World, live: Option<f32>) {
    let mut any = world.query_filtered::<(), With<LooseGround>>();
    let none = any.iter(world).next().is_none();
    let mut upkeep = world.remove_resource::<Upkeep>().unwrap_or_default();
    if none && upkeep.beds.is_empty() {
        world.insert_resource(upkeep);
        return;
    }
    let mut physics = world.remove_resource::<Physics3d>().unwrap_or_default();
    let mut felt = world.remove_resource::<GroundFelt>().unwrap_or_default();
    felt.turn();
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
    let mut paces_changed = grounds.len() != upkeep.beds.len();
    let walkers = walkers(world);
    for (entity, ground, at) in grounds {
        let known = world.entity_mut(entity).take::<GroundBed>();
        let same = |b: &GroundBed| b.is_from(&ground, at);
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
                paces: (u64::MAX, Arc::default()),
                scenery: None,
                pieces: Vec::new(),
            });
            upkeep.beds.len() - 1
        });
        let kept = &mut upkeep.beds[at];
        read_floor(&mut bed, kept, &physics, upkeep.tick);
        if let Some(dt) = live {
            press_bodies(
                &mut bed,
                kept.entity,
                &physics,
                dt,
                (&mut upkeep.falls, &mut felt),
            );
            press_feet(&mut bed, &walkers, &mut upkeep.feet, dt, &mut felt);
            bed.bed.settle(dt);
        }
        solidify(&bed, kept, &mut physics);
        let now = bed.bed.revision();
        if kept.paces.0 != now {
            kept.paces.0 = now;
            Arc::make_mut(&mut kept.paces.1).update(&bed);
            paces_changed = true;
        }
        world.entity_mut(entity).insert(bed);
    }
    if paces_changed {
        let paces: Vec<_> = upkeep.beds.iter().map(|k| k.paces.1.clone()).collect();
        physics.set_soils((!paces.is_empty()).then(|| {
            // Un sol qui en recouvre un autre : le plus pénible compte.
            Arc::new(move |p: DVec3| paces.iter().filter_map(|s| s.at(p)).fold(1.0, f32::min))
                as se_physics::SoilMap
        }));
    }
    upkeep.falls.retain(|e, _| physics.mass_of(*e).is_some());
    upkeep
        .feet
        .retain(|f| walkers.binary_search_by_key(&f.entity, |w| w.0).is_ok());
    world.insert_resource(physics);
    world.insert_resource(felt);
    world.insert_resource(upkeep);
}

/// Relève le décor sous un sol, quand il a changé.
fn read_floor(bed: &mut GroundBed, kept: &mut Kept, physics: &Physics3d, tick: u64) {
    let now = physics.scenery_revision();
    if kept.scenery == Some(now) || (kept.scenery.is_some() && !tick.is_multiple_of(10)) {
        return;
    }
    kept.scenery = Some(now);
    bed.lie_on(physics, kept.entity);
}

/// Refait les morceaux solides dont le relief a changé.
fn solidify(bed: &GroundBed, kept: &mut Kept, physics: &mut Physics3d) {
    let relief = &bed.bed;
    let size = relief.size();
    let pieces = (size - 1 + PIECE - 1) / PIECE;
    kept.pieces.resize((pieces.x * pieces.y) as usize, u64::MAX);
    let mut left = REBUILT;
    let fresh = kept.pieces.contains(&u64::MAX);
    let up_to_date = kept.scenery == Some(physics.scenery_revision());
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
            physics.remove_static(kept.entity, SOFT_PART | slot as u64);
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
        if let Err(e) = physics.reshape_static(kept.entity, SOFT_PART | slot as u64, &collider) {
            eprintln!("sol meuble : {e}");
        }
    }
    if up_to_date {
        // Nos propres morceaux ne changent pas le décor dessous ; un changement venu d'ailleurs et
        // pas encore lu doit le rester.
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
fn press_bodies(
    bed: &mut GroundBed,
    own: Entity,
    physics: &Physics3d,
    dt: f32,
    (falls, felt): (&mut HashMap<Entity, f32>, &mut GroundFelt),
) {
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
        let falling = (-solid.velocity_at(0.5 * (from + to)).y).max(0.0);
        let before = falls.insert(solid.entity, falling).unwrap_or(0.0);
        // Dessous de l'objet, colonne par colonne.
        let first = (bed.bed.column(a) - 1).max(IVec2::ZERO);
        let last = (bed.bed.column(b) + 1).min(bed.bed.size() - 1);
        if last.cmplt(first).any() {
            continue;
        }
        let count = last - first + 1;
        let mut under = vec![None; (count.x * count.y) as usize];
        let mut tops = vec![0.0; under.len()];
        let (mut touched, mut sunk) = (0.0f32, 0.0f32);
        for c in columns(count) {
            let at = first + c;
            let Some(height) = bed.bed.top(at) else {
                continue;
            };
            let flat = at.as_vec2() * cell;
            let world =
                (bed.corner + DVec3::new(flat.x.into(), height.into(), flat.y.into())).as_vec3();
            let Some(bottom) = underside(&solid, world, 1.0) else {
                continue;
            };
            let gap = bottom - world.y;
            let slot = (c.x + c.y * count.x) as usize;
            (under[slot], tops[slot]) = (Some(height + gap), height);
            if gap < 0.02 {
                touched += 1.0;
                sunk += bed.bed.stack(at).map_or(0.0, |s| f32::from(s.sunk) * 1e-4);
            }
        }
        if touched == 0.0 {
            continue;
        }
        // Il s'arrête où le sol a pris son poids et son élan ; plus il entre, plus il porte.
        let fall = (before.max(falling) - 2.0 * GRAVITY * dt).max(0.0);
        let already = sunk / touched;
        let holds = |deeper: f32| {
            let columns = under.iter().zip(&tops);
            let inside = columns.filter(|(u, t)| u.is_some_and(|u| u - **t < 0.02 + deeper));
            let area = inside.count().max(1) as f32 * cell * cell;
            let stop = 0.5 * mass * fall * fall / deeper.max(0.01);
            soil.sink((mass * GRAVITY + stop) / area, area.sqrt()) <= already + deeper
        };
        let depths = (0..=DEEPEST).map(|k| k as f32 * 0.01);
        let want = depths.into_iter().find(|d| holds(*d));
        let deeper = want.unwrap_or(DEEPEST as f32 * 0.01);
        let deeper = deeper.min(PLUNGE.max(fall * dt));
        let stop = 0.5 * mass * fall * fall / deeper.max(0.01);
        let load = mass * GRAVITY + stop;
        felt.note(Felt {
            speed: flat_speed(solid.velocity_at(0.5 * (from + to))),
            ..Felt::new(solid.entity, FeltBy::Body, bed.bed.kind(), load, already)
        });
        if deeper < 2e-3 {
            for c in columns(count) {
                let bottom = under[(c.x + c.y * count.x) as usize];
                let top = bed.bed.top(first + c);
                if bottom.zip(top).is_some_and(|(b, t)| b - t < 0.02) {
                    bed.bed.cover(first + c);
                }
            }
            continue;
        }
        let below = |c: IVec2| {
            let inside = c.cmpge(IVec2::ZERO).all() && c.cmplt(count).all();
            inside.then(|| under[(c.x + c.y * count.x) as usize])?
        };
        bed.bed.press(a - cell, b + cell, |p| {
            let c = (p / cell).round().as_ivec2() - first;
            // La colonne juste à côté descend aussi : la pente entre deux colonnes tiendrait
            // sinon l'objet perché sur le bord de son trou.
            let near = columns(IVec2::splat(3)).filter_map(|d| below(c + d - 1));
            let bottom = below(c).or_else(|| near.reduce(f32::min))?;
            Some(bottom - deeper)
        });
    }
}

/// Personnage qui marche : pieds, vitesse, au sol, masse.
type Walker = (Entity, DVec3, Vec3, bool, f32);

fn walkers(world: &mut World) -> Vec<Walker> {
    let mut query = world.query::<(Entity, &Transform3d, &CharacterController)>();
    let mut out: Vec<Walker> = query
        .iter(world)
        .map(|(e, t, c)| {
            let mass = c.config.mass;
            (e, t.position(), c.state.moving, c.state.grounded, mass)
        })
        .collect();
    out.sort_by_key(|w| w.0);
    out
}

/// Pas des personnages : une empreinte par pied, au rythme de la marche.
fn press_feet(
    bed: &mut GroundBed,
    walkers: &[Walker],
    feet: &mut Vec<Feet>,
    dt: f32,
    felt: &mut GroundFelt,
) {
    for (entity, at, moving, grounded, mass) in walkers {
        let slot = feet.iter().position(|f| f.entity == *entity);
        let slot = slot.unwrap_or_else(|| {
            feet.push(Feet {
                entity: *entity,
                last: *at,
                walked: 0.0,
                left: false,
                stood: false,
                sunk: 0.0,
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
        let weight = mass * GRAVITY;
        let pace = bed.footing(*at).map(|g| {
            let pressure = weight * HEEL / SOLE;
            (g.kind, g.pace(pressure, 2.0 * SHOE.y))
        });
        if let Some(sunk) = tread(bed, *at, way, &prints, *mass) {
            f.sunk = sunk;
        }
        if let Some((soil, pace)) = pace {
            felt.note(Felt {
                peak: if still { weight } else { weight * HEEL },
                pace,
                speed: step / dt,
                ..Felt::new(*entity, FeltBy::Feet, soil, weight, f.sunk)
            });
        }
    }
}

/// Enfonce des pieds écartés de `prints` mètres autour de `at`, tournés vers `way`. Rend leur
/// enfoncement.
fn tread(bed: &mut GroundBed, at: DVec3, way: Vec2, prints: &[f32], mass: f32) -> Option<f32> {
    let soil = Soil::of(bed.bed.kind());
    let sink = soil.sink(mass * GRAVITY * HEEL / SOLE, 2.0 * SHOE.y);
    let mut deepest: Option<f32> = None;
    for side in prints {
        let middle = bed.local(at) + way.perp() * *side;
        let Some(ground) = bed.bed.footing(middle) else {
            continue;
        };
        let whole = sink.min(soil.floor(ground.deep + ground.sunk));
        deepest = Some(deepest.unwrap_or(0.0).max(whole));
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
    deepest
}
