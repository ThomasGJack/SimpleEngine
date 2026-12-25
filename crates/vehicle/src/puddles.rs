//! Eau au sol (phase 194) : flaques, film et passages de roues, carré par carré autour des
//! voitures et de la caméra.
//!
//! Le relief vient du décor lui-même, la pluie et le séchage du ciel vivant : le serveur et
//! chaque client calculent donc les mêmes flaques sans rien s'envoyer. Un carré dont on ne connaît
//! pas l'histoire la rejoue depuis le ciel.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glam::{DVec2, DVec3, Vec3};
use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_ecs::{Environment, LivingSky, Transform3d};
use se_physics::Physics3d;
use se_sky::{Basins, FILM, Ground as WetGround, GroundKind, Puddle, SkyNow, evaporation, spells};

use crate::components::Vehicle;
use crate::machine::{Core, Element};
use crate::params::VehicleParams;
use crate::real::RealCarParams;
use crate::solid::{WorldGround, only};
use crate::state::{FLAG_GROUNDED, VehicleState};
use crate::surface::Surface;

/// Côté (m) d'un carré.
pub const TILE: f64 = 64.0;
/// Cases du relief par côté d'un carré (1 m).
const CELLS: usize = 64;
/// Bord de décor lu autour d'un carré : une flaque à cheval sur deux carrés est la même vue des
/// deux.
const HALO: usize = 32;
/// Cases des traces de roues par côté d'un carré (50 cm).
pub const TRACKS: usize = 128;
/// Temps du ciel (s) entre deux pas d'un carré, et au-delà duquel son histoire est rejouée.
const REFRESH: f64 = 2.0;
const LOST: f64 = 90.0;
/// Temps du ciel (s) après lequel un carré où plus personne n'est est oublié.
const FORGET: f64 = 600.0;
/// Ticks entre deux relectures d'un carré quand le décor a changé.
const REREAD: u64 = 10;
/// Part du film qu'un pneu laisse derrière lui, et film (mm) qu'il ne chasse pas.
const LEFT: f32 = 0.55;
const STUCK: f32 = 0.05;
/// Un sol plus bas (m) que le dessus du décor est à l'abri.
const SHELTER: f32 = 0.6;

type Key = (i32, i32);

/// Relief lu d'un carré.
#[derive(Debug, PartialEq)]
struct Shape {
    heights: Vec<f32>,
    kinds: Vec<GroundKind>,
}

/// Carré de sol et son eau.
#[derive(Debug)]
struct Tile {
    ground: WetGround,
    /// Pluie du moment (mm/h).
    rain: f32,
    clock: f64,
    /// Relief qui a servi, dans l'ordre des neuf carrés.
    made_of: Vec<Arc<Shape>>,
    /// Part du film que les roues ont laissée ; vide tant que personne n'est passé.
    tracks: Vec<f32>,
    /// Change à chaque pas et à chaque passage.
    revision: u64,
}

/// Eau au sol autour des voitures et de la caméra.
#[derive(Resource, Debug, Default)]
pub struct Puddles {
    shapes: HashMap<Key, (Arc<Shape>, u64)>,
    tiles: HashMap<Key, Tile>,
    /// Lieu suivi par l'affichage, en plus des voitures.
    eye: Option<DVec2>,
    /// Révision du décor à la dernière lecture de chaque carré.
    revision: u64,
    counter: u64,
    tick: u64,
    /// Il pleut, ou il a plu il y a peu.
    wet: bool,
    /// Place des roues au dernier passage.
    wheels: HashMap<Entity, Vec<DVec2>>,
}

fn key_of(at: DVec2) -> Key {
    let k = (at / TILE).floor();
    (k.x as i32, k.y as i32)
}

fn corner_of(key: Key) -> DVec2 {
    DVec2::new(key.0.into(), key.1.into()) * TILE
}

fn around(key: Key) -> impl Iterator<Item = Key> {
    (-1..=1).flat_map(move |dz| (-1..=1).map(move |dx| (key.0 + dx, key.1 + dz)))
}

/// Sorte de sol d'un revêtement, pour l'eau.
#[must_use]
pub fn kind_of(surface: Surface) -> GroundKind {
    match surface {
        Surface::Gravel => GroundKind::Gravel,
        Surface::Dirt => GroundKind::Dirt,
        Surface::Grass => GroundKind::Grass,
        Surface::Sand => GroundKind::Sand,
        Surface::Asphalt
        | Surface::Concrete
        | Surface::Rock
        | Surface::Snow
        | Surface::Ice
        | Surface::Wood
        | Surface::Metal => GroundKind::Hard,
    }
}

impl Shape {
    fn read(world: &World, key: Key) -> Self {
        let corner = corner_of(key);
        let origin = DVec3::new(corner.x, 0.0, corner.y);
        let ground = WorldGround::around(world, None, origin);
        let from = (origin - ground.start()).as_vec3();
        let rows: Vec<usize> = (0..CELLS).collect();
        let read = se_core::par_map(&rows, 4, |_, z| {
            (0..CELLS)
                .map(|x| {
                    let (px, pz) = (from.x + x as f32 + 0.5, from.z + *z as f32 + 0.5);
                    let (height, surface) = ground.top(px, pz);
                    (height, kind_of(surface))
                })
                .collect::<Vec<_>>()
        });
        let (heights, kinds) = read.into_iter().flatten().unzip();
        Self { heights, kinds }
    }
}

impl Tile {
    fn new(key: Key, made_of: Vec<Arc<Shape>>) -> Self {
        let side = CELLS + 2 * HALO;
        let count = side * side;
        let (mut heights, mut kinds) = (Vec::with_capacity(count), Vec::with_capacity(count));
        for z in 0..side {
            for x in 0..side {
                // Position dans les neuf carrés, depuis le coin du premier.
                let (gx, gz) = (x + CELLS - HALO, z + CELLS - HALO);
                let shape = made_of.get(gz / CELLS * 3 + gx / CELLS);
                let i = gz % CELLS * CELLS + gx % CELLS;
                let read = |s: &Arc<Shape>| Some((*s.heights.get(i)?, *s.kinds.get(i)?));
                let (h, k) = shape.and_then(read).unwrap_or_default();
                heights.push(h);
                kinds.push(k);
            }
        }
        let corner = corner_of(key) - HALO as f64;
        Self {
            ground: WetGround::new(corner, Basins::new(side, 1.0, heights, kinds)),
            rain: 0.0,
            clock: f64::NEG_INFINITY,
            made_of,
            tracks: Vec::new(),
            revision: 0,
        }
    }

    fn track(&self, at: DVec2, corner: DVec2) -> f32 {
        cell_of(at, corner)
            .and_then(|i| self.tracks.get(i).copied())
            .unwrap_or(1.0)
    }
}

/// Case de trace d'un point d'un carré.
fn cell_of(at: DVec2, corner: DVec2) -> Option<usize> {
    let q = (at - corner) * (TRACKS as f64 / TILE);
    let inside = |v: f64| (0.0..TRACKS as f64).contains(&v);
    (inside(q.x) && inside(q.y)).then(|| q.y as usize * TRACKS + q.x as usize)
}

/// Sol sec autour de `at`, lu dans le décor.
#[must_use]
pub(crate) fn patch(world: &World, at: DVec2) -> WetGround {
    let key = key_of(at);
    let shapes = around(key).map(|k| Arc::new(Shape::read(world, k)));
    Tile::new(key, shapes.collect()).ground
}

impl Puddles {
    /// L'affichage montre aussi l'eau autour de `eye` (X, Z).
    pub fn watch(&mut self, eye: DVec2) {
        self.eye = eye.is_finite().then_some(eye);
    }

    /// Eau sous une roue ou un pied posé en `at`. `None` : lieu pas encore calculé.
    #[must_use]
    pub fn at(&self, at: DVec3) -> Option<Puddle> {
        let place = DVec2::new(at.x, at.z);
        let key = key_of(place);
        let tile = self.tiles.get(&key)?;
        let (shape, _) = self.shapes.get(&key)?;
        let local = place - corner_of(key);
        let cell = local.y as usize * CELLS + local.x as usize;
        if shape
            .heights
            .get(cell)
            .is_some_and(|top| f64::from(top - SHELTER) > at.y)
        {
            return Some(Puddle::default());
        }
        let mut water = tile.ground.at(place);
        water.film *= tile.track(place, corner_of(key));
        Some(water)
    }

    /// Carrés connus parmi celui de `eye` et ses huit voisins, avec leur coin et le numéro de leur
    /// dernier changement.
    pub fn near(&self, eye: DVec2) -> impl Iterator<Item = (DVec2, u64)> {
        around(key_of(eye)).filter_map(|key| Some((corner_of(key), self.tiles.get(&key)?.revision)))
    }

    /// Cases de 50 cm du carré de coin `corner`, par Z puis X : niveau de l'eau (mm) au-dessus du
    /// sol moyen, défauts du sol (mm), film (0 à 1) et hauteur du sol (m).
    #[must_use]
    pub fn texels(&self, corner: DVec2) -> Option<Vec<[f32; 4]>> {
        let key = key_of(corner + 1.0);
        let tile = self.tiles.get(&key)?;
        let (shape, _) = self.shapes.get(&key)?;
        let mut out = Vec::with_capacity(TRACKS * TRACKS);
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        // Entre les centres des quatre cases voisines du relief.
        let q = |v: usize| (v as f32 + 0.5) * 0.5 - 0.5 + HALO as f32;
        for z in 0..TRACKS {
            for x in 0..TRACKS {
                let (u, v) = (q(x), q(z));
                let (i, j) = (u as usize, v as usize);
                let level = |di, dj| tile.ground.level(i + di, j + dj).0;
                let near = mix(level(0, 0), level(1, 0), u.fract());
                let far = mix(level(0, 1), level(1, 1), u.fract());
                let kind = (tile.ground)
                    .level(u.round() as usize, v.round() as usize)
                    .1;
                let track = tile.tracks.get(z * TRACKS + x).copied().unwrap_or(1.0);
                let height = shape.heights.get(z / 2 * CELLS + x / 2).copied();
                out.push([
                    mix(near, far, v.fract()),
                    kind.roughness(),
                    tile.ground.film(kind) / FILM * track,
                    height.unwrap_or_default(),
                ]);
            }
        }
        Some(out)
    }

    /// Pluie (mm/h) qui tombe en `at`, 0 sous un toit ou hors des carrés connus.
    #[must_use]
    pub fn rain_at(&self, at: DVec3) -> f32 {
        let key = key_of(DVec2::new(at.x, at.z));
        let open = self.at(at).is_some_and(|p| p.film > 0.0);
        (self.tiles.get(&key).filter(|_| open)).map_or(0.0, |t| t.rain)
    }

    /// Il n'a pas plu : rien à calculer.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        !self.wet
    }

    /// Nombre de passages de [`puddle_system`] : dit à l'affichage si le jeu avance.
    #[must_use]
    pub fn turns(&self) -> u64 {
        self.tick
    }

    /// Où est passée l'eau (L) du carré qui contient `at`, et ce qu'il en reste.
    #[must_use]
    pub fn budget(&self, at: DVec2) -> Option<(se_sky::Budget, f64)> {
        let tile = self.tiles.get(&key_of(at))?;
        Some((tile.ground.budget, tile.ground.held()))
    }

    /// Un carré de relief qui manque, le plus utile d'abord ; sinon un ancien à relire.
    fn read_one(&mut self, world: &World, wanted: &[Key]) {
        let missing = (wanted.iter())
            .flat_map(|k| around(*k))
            .find(|k| !self.shapes.contains_key(k));
        let revision = self.revision;
        let key = missing.or_else(|| {
            let old = |k: &Key| self.shapes.get(k).is_some_and(|(_, r)| *r != revision);
            let turn = self.tick.is_multiple_of(REREAD);
            turn.then(|| wanted.iter().flat_map(|k| around(*k)).find(old))?
        });
        let Some(key) = key else { return };
        let read = Shape::read(world, key);
        match self.shapes.get_mut(&key) {
            Some((known, seen)) if **known == read => *seen = revision,
            _ => {
                self.shapes.insert(key, (Arc::new(read), revision));
            }
        }
    }

    /// Met `key` à l'heure du ciel. `true` si son histoire a été rejouée, ce qui est long.
    fn follow(&mut self, key: Key, sky: &LivingSky, env: &Environment, replay: bool) -> bool {
        let made_of: Option<Vec<_>> = around(key)
            .map(|k| self.shapes.get(&k).map(|(s, _)| Arc::clone(s)))
            .collect();
        let Some(made_of) = made_of else { return false };
        let known = self.tiles.get(&key);
        let same = known.is_some_and(|t| {
            t.made_of
                .iter()
                .zip(&made_of)
                .all(|(a, b)| Arc::ptr_eq(a, b))
        });
        let late = known.map_or(f64::INFINITY, |t| sky.clock - t.clock);
        if same && (0.0..REFRESH).contains(&late) {
            return false;
        }
        let center = corner_of(key) + 0.5 * TILE;
        self.counter += 1;
        if same && (0.0..LOST).contains(&late) {
            let here = SkyNow::new(sky, env).sample(center.x, center.y);
            let rain = if here.snowing { 0.0 } else { here.rain };
            let Some(tile) = self.tiles.get_mut(&key) else {
                return false;
            };
            let was_dry = tile.ground.is_dry();
            tile.ground
                .step(rain, evaporation(sky, env, here.cover), late as f32);
            tile.clock = sky.clock;
            tile.rain = rain;
            // La pluie recouvre les traces.
            if !tile.tracks.is_empty() {
                let back = rain * late as f32 / 3600.0 / FILM;
                tile.tracks
                    .iter_mut()
                    .for_each(|t| *t = (*t + back).min(1.0));
                if tile.ground.is_dry() || tile.tracks.iter().all(|t| *t >= 1.0) {
                    tile.tracks = Vec::new();
                }
            }
            if !(was_dry && tile.ground.is_dry()) {
                tile.revision = self.counter;
            }
            return false;
        }
        if !replay {
            return false;
        }
        let tracks = self
            .tiles
            .remove(&key)
            .map(|t| t.tracks)
            .unwrap_or_default();
        let mut tile = Tile::new(key, made_of);
        if sky.temperature >= 1.0 {
            let start = f64::NEG_INFINITY.max(sky.clock - f64::from(se_ecs::WET_MEMORY));
            for spell in spells(sky, env, &[center], (center, 100.0), start) {
                let rain = spell.rain.first().copied().unwrap_or_default();
                tile.ground.step(rain, spell.drying, spell.seconds);
                tile.rain = rain;
            }
        }
        tile.clock = sky.clock;
        tile.tracks = tracks;
        tile.revision = self.counter;
        self.tiles.insert(key, tile);
        true
    }

    /// Une roue est passée de `from` à `to` : elle chasse le film. `false` : trop peu bougé pour
    /// compter, `from` reste le départ.
    fn roll(&mut self, from: DVec2, to: DVec2) -> bool {
        let length = from.distance(to);
        if length < 0.05 {
            return false;
        }
        // Une voiture déplacée d'un coup n'a pas roulé.
        if length > 8.0 {
            return true;
        }
        let steps = (length / 0.25).ceil() as usize;
        let mut last = None;
        for i in 1..=steps {
            let at = from.lerp(to, i as f64 / steps as f64);
            let key = key_of(at);
            let Some(cell) = cell_of(at, corner_of(key)) else {
                continue;
            };
            if last.replace((key, cell)) == Some((key, cell)) {
                continue;
            }
            let Some(tile) = self.tiles.get_mut(&key) else {
                continue;
            };
            let film = tile.ground.at(at).film;
            if film <= STUCK {
                continue;
            }
            if tile.tracks.is_empty() {
                tile.tracks = vec![1.0; TRACKS * TRACKS];
            }
            let floor = STUCK / film;
            if let Some(t) = tile.tracks.get_mut(cell)
                && *t > floor
            {
                *t = (*t * LEFT).max(floor);
                self.counter += 1;
                tile.revision = self.counter;
            }
        }
        true
    }
}

/// Où les roues d'un véhicule touchent le sol (dans son repère), et leur rayon (m).
#[must_use]
pub fn wheel_places(params: &VehicleParams) -> Vec<(Vec3, f32)> {
    let car = |p: &RealCarParams| {
        let corner = |i: usize| {
            let side = if i.is_multiple_of(2) { -0.5 } else { 0.5 };
            let end = if i < 2 { -0.5 } else { 0.5 };
            let at = Vec3::new(side * p.track, -p.ride_height, end * p.wheelbase);
            (at, p.wheel_radius)
        };
        (0..4).map(corner).collect()
    };
    match params {
        VehicleParams::RealCar(p) => car(p),
        VehicleParams::Built(b) => match &b.core {
            Core::Car(p) => car(p),
            Core::Machine(m) => (m.elements.iter())
                .filter_map(|(at, _, e)| match e {
                    Element::Wheel(w) => Some((*at - Vec3::Y * w.radius, w.radius)),
                    _ => None,
                })
                .collect(),
        },
        _ => Vec::new(),
    }
}

/// Système : tient à jour l'eau au sol autour des voitures et de la caméra.
pub fn puddle_system(world: &mut World) {
    let (Some(sky), Some(env)) = (
        only::<LivingSky>(world).cloned(),
        only::<Environment>(world).copied(),
    ) else {
        world.remove_resource::<Puddles>();
        return;
    };
    let mut puddles = world.remove_resource::<Puddles>().unwrap_or_default();
    puddles.tick += 1;
    puddles.revision = (world.get_resource::<Physics3d>()).map_or(0, Physics3d::scenery_revision);
    let mut cars = world.query::<(
        Entity,
        &Vehicle,
        &Transform3d,
        Option<&VehicleState>,
        Option<&se_ecs::EntityId>,
    )>();
    let mut wheels: Vec<(u64, Entity, Vec<DVec2>, bool)> = cars
        .iter(world)
        .filter_map(|(e, vehicle, t, state, id)| {
            let places = wheel_places(&vehicle.params);
            let (at, turn) = (t.position(), t.quat());
            let on = state.is_none_or(|s| s.has(FLAG_GROUNDED));
            let spots: Vec<DVec2> = (places.iter())
                .map(|(p, _)| {
                    let p = at + (turn * *p).as_dvec3();
                    DVec2::new(p.x, p.z)
                })
                .collect();
            (at.is_finite() && !spots.is_empty()).then_some((
                id.map_or(u64::MAX, |i| i.0),
                e,
                spots,
                on,
            ))
        })
        .collect();
    wheels.sort_unstable_by_key(|w| (w.0, w.1));
    // Rien ne tombe et rien ne sèche : rien à suivre.
    let mut wanted: Vec<Key> = Vec::new();
    let mut seen = HashSet::new();
    let eye = puddles.eye.map(key_of);
    let keys = (eye.into_iter().flat_map(around))
        .chain(wheels.iter().map(|w| key_of(0.5 * (w.2[0] + w.2[3]))));
    let now = SkyNow::new(&sky, &env);
    let wet = sky.falls.iter().any(|f| f.rain > 0.0)
        || now.layer_rain() > 0.0
        || sky.systems.iter().any(|s| s.rain > 0.0);
    puddles.wet = wet;
    if wet {
        wanted.extend(keys.filter(|k| seen.insert(*k)));
    }
    if let Some(eye) = eye {
        // La case de la caméra d'abord, puis ses voisines.
        wanted.sort_by_key(|k| (k.0 - eye.0).abs().max((k.1 - eye.1).abs()).min(3));
    }
    if !wanted.is_empty() {
        puddles.read_one(world, &wanted);
    }
    let mut replay = true;
    for key in &wanted {
        if puddles.follow(*key, &sky, &env, replay) {
            replay = false;
        }
    }
    let clock = sky.clock;
    let useful = |t: &Tile| (0.0..FORGET).contains(&(clock - t.clock));
    puddles.tiles.retain(|_, t| useful(t));
    if puddles.shapes.len() > 16 * (wanted.len() + 4) {
        let near: HashSet<Key> = wanted.iter().flat_map(|k| around(*k)).collect();
        puddles.shapes.retain(|k, _| near.contains(k));
    }
    let before = std::mem::take(&mut puddles.wheels);
    if !puddles.tiles.is_empty() {
        for (_, entity, spots, on) in &mut wheels {
            if let Some(old) = before.get(entity).filter(|_| *on) {
                for (from, to) in old.iter().zip(spots) {
                    if !puddles.roll(*from, *to) {
                        *to = *from;
                    }
                }
            }
        }
        puddles.wheels = wheels.into_iter().map(|w| (w.1, w.2)).collect();
    }
    world.insert_resource(puddles);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use se_ecs::CloudCover;

    /// Un quart d'heure de pluie à 10 mm/h, puis le soleil.
    fn world(rain_seconds: u32) -> World {
        let mut world = World::new();
        let env = Environment {
            time_of_day: 13.0,
            wind: [2.0, 0.0],
            ..Environment::default()
        };
        let mut sky = LivingSky {
            cover: Some(CloudCover {
                cumulus: 0.0,
                stratus: 0.0,
                cirrus: 0.0,
                rain: 0.0,
            }),
            ..LivingSky::default()
        };
        sky.advance(1.0, &env);
        sky.cover = Some(CloudCover {
            stratus: 1.0,
            rain: 10.0,
            ..sky.cover.unwrap()
        });
        for _ in 0..rain_seconds {
            sky.advance(1.0, &env);
        }
        world.spawn((env, sky));
        world
    }

    fn pass(world: &mut World, seconds: f32) {
        let mut query = world.query::<(&mut LivingSky, &Environment)>();
        let (mut sky, env) = query.single_mut(world).unwrap();
        let env = *env;
        sky.advance(seconds, &env);
        puddle_system(world);
    }

    #[test]
    fn a_newcomer_sees_the_same_puddles_as_those_who_lived_the_rain() {
        let mut old = world(1);
        old.init_resource::<Puddles>();
        old.resource_mut::<Puddles>().watch(DVec2::ZERO);
        let mut query = old.query::<&mut LivingSky>();
        let rainy = query.single(&old).unwrap().cover;
        for i in 0..2400 {
            if i == 900 {
                query.single_mut(&mut old).unwrap().cover = None;
            }
            pass(&mut old, 1.0);
        }
        assert!(rainy.is_some());
        // Un nouveau reçoit le même ciel et ne sait rien d'autre.
        let mut new = World::new();
        let (sky, env) = (
            only::<LivingSky>(&old).cloned().unwrap(),
            only::<Environment>(&old).copied().unwrap(),
        );
        new.spawn((env, sky));
        new.init_resource::<Puddles>();
        new.resource_mut::<Puddles>().watch(DVec2::ZERO);
        for _ in 0..60 {
            pass(&mut new, 0.05);
        }
        for _ in 0..60 {
            pass(&mut old, 0.05);
        }
        let mut wet = 0;
        for i in 0..400 {
            let at = DVec3::new(f64::from(i % 20) * 1.7, 0.0, f64::from(i / 20) * 1.3);
            let a = old.resource::<Puddles>().at(at).unwrap();
            let b = new.resource::<Puddles>().at(at).unwrap();
            assert!((a.film - b.film).abs() < 0.05, "{a:?} contre {b:?}");
            assert!((a.depth - b.depth).abs() < 0.1, "{a:?} contre {b:?}");
            wet += usize::from(a.depth > 0.3);
        }
        assert!((8..200).contains(&wet), "{wet} points dans une flaque");
        let (budget, held) = old.resource::<Puddles>().budget(DVec2::ONE).unwrap();
        let out = budget.run_off + budget.soaked + budget.evaporated + held;
        assert!(
            (out / budget.fallen - 1.0).abs() < 0.01,
            "{budget:?} {held}"
        );
    }

    #[test]
    fn wheels_leave_a_drier_track_that_rain_covers_again() {
        let mut w = world(600);
        w.init_resource::<Puddles>();
        w.resource_mut::<Puddles>().watch(DVec2::ZERO);
        for _ in 0..40 {
            pass(&mut w, 0.05);
        }
        let mut puddles = w.resource_mut::<Puddles>();
        let (on, off) = (DVec3::new(10.1, 0.0, 5.1), DVec3::new(10.1, 0.0, 9.1));
        let film = puddles.at(on).unwrap().film;
        assert!((film - FILM).abs() < 0.01, "{film}");
        for _ in 0..3 {
            for i in 0..20 {
                let x = |i: i32| DVec2::new(f64::from(i), 5.1);
                puddles.roll(x(i), x(i + 1));
            }
        }
        let track = puddles.at(on).unwrap().film;
        assert!(track < 0.3 * film, "{track}");
        assert_eq!(puddles.at(off).unwrap().film, film);
        for _ in 0..240 {
            pass(&mut w, 1.0);
        }
        assert!(w.resource::<Puddles>().at(on).unwrap().film > 0.95 * FILM);
    }
}
