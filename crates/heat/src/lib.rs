//! Phase 154 : chaleur et feu, décidés au serveur et calculés seulement là où la température
//! change.
//!
//! - Un objet en vraie matière (`RealMaterial`) est découpé en cellules ([`Grid`]) : la chaleur
//!   y avance par conduction, en sort par convection et rayonnement, et sa matière fond, sèche
//!   ou brûle avec les valeurs de `se_matter` ([`solid`]).
//! - Un feu chauffe ce qui l'entoure ([`fire`]) : il se propage quand la surface voisine atteint
//!   sa température d'allumage, et rien ne lui est dit de plus.
//! - Une cuve (`LiquidTank`) chauffe, gèle, bout ou brûle ([`tank`]) ; une pièce (`RoomAir`)
//!   garde sa chaleur et perd son oxygène ([`room`]).
//!
//! Le résultat visible est le composant `Heat`, le seul envoyé aux clients. La destruction
//! (phase 119) multiplie sa résistance par `Heat.strength` ; les PNJ et les scripts lisent `Signal::Fire`.

mod authoring;
pub mod fire;
mod grid;
mod molten;
pub mod room;
pub mod solid;
pub mod tank;
pub mod wildfire;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use bevy_ecs::entity::Entity;
use bevy_ecs::query::{Or, QueryState, With, Without};
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::Vec3;
use se_command::{EntityId, Signal, Signals};
use se_core::{Engine, FixedStep};
use se_ecs::{
    Climate, CloudCover, Environment, Heat, HeatSource, HeatState, LiquidFlow, LiquidTank,
    LivingSky, RealMaterial, RoomAir, SmokeFire, Spray, SprayAgent, Transform3d, WildfireView,
};
use se_liquid::{Basins, FlowField, LiquidReport};
use se_matter::{AIR_OXYGEN, Library, STEFAN_BOLTZMANN, Thermal};
use se_physics::{Collider3d, Physics3d, RayQuery3d};
use se_sky::{SkyNow, Updrafts};
use se_wind::WindField;

pub use authoring::{
    HeatRequest, Plan, RoomRequest, SprayRequest, blackbody_report, describe_heat, describe_point,
    heat_command, room_command, spray_command,
};
pub use grid::{Block, Grid, Side, long_axis};

pub use fire::Emitter;
pub use solid::Exposure;
pub use wildfire::light_plants;

use fire::hotter;
use molten::MoltenPools;
use solid::{Around, Input, Source};

/// Les échanges entre objets sont refaits tous les ce nombre de pas.
const EXCHANGE: u64 = 4;
/// `Heat` est publié tous les ce nombre de pas (2 fois par seconde à 20 Hz).
const PUBLISH: u64 = 10;
/// Flux (W/m²) à partir duquel un objet froid commence à être calculé.
const WAKE: f64 = 400.0;
/// Écart (K) sous lequel un objet est considéré à la température de l'air.
const COLD: f64 = 0.5;
/// Une cellule plus grande (m³) ne sent pas un feu : un terrain n'est pas un combustible.
const HUGE: f64 = 1.0;
/// Échange entre deux objets qui se touchent (W/(m².K)).
const TOUCH: f64 = 500.0;
/// Distance (m) sous laquelle deux objets se touchent.
const GAP: f32 = 0.006;
/// Tenue de la mousse (s).
const FOAM: f64 = 120.0;
/// En dessous de cette température (K), un objet ne chauffe pas ses voisins à distance.
const RADIANT: f64 = 450.0;

/// Ce que le calcul a rencontré, relu par l'éditeur et les outils.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct HeatReport {
    /// Objets calculés au dernier pas.
    pub active: usize,
    /// Objets en flammes.
    pub burning: usize,
    /// Ce qui n'a pas pu être calculé, une phrase par problème.
    pub problems: BTreeSet<String>,
}

/// Ce qui se recalcule sans rien perdre.
#[derive(Resource, Default)]
struct Cache {
    library: Option<Library>,
    thermals: HashMap<String, Result<Thermal, String>>,
    exposures: HashMap<Entity, Vec<Exposure>>,
    shapes: grid::Shapes,
    /// Compteur de pas : seulement un rythme, jamais une donnée du jeu.
    tick: u64,
}

impl Cache {
    fn refresh(&mut self, world: &World) {
        let changed = world
            .get_resource_ref::<se_command::MatterLibrary>()
            .is_some_and(|l| bevy_ecs::change_detection::DetectChanges::is_changed(&l));
        if self.library.is_none() || changed {
            self.thermals.clear();
            self.library = se_command::MatterLibrary::of(world).ok();
        }
    }

    fn thermal(&mut self, name: &str) -> Result<Thermal, String> {
        if let Some(known) = self.thermals.get(name) {
            return known.clone();
        }
        let found = self
            .library
            .as_ref()
            .ok_or_else(|| "bibliothèque de matériaux illisible".to_owned())
            .and_then(|l| l.thermal(name).map_err(|e| e.to_string()));
        self.thermals.insert(name.to_owned(), found.clone());
        found
    }
}

/// Installe la chaleur et le feu. À appeler juste après `se_liquid::install_liquids`.
pub fn install_heat(engine: &mut Engine) {
    engine.world.insert_resource(Cache::default());
    engine.world.insert_resource(HeatReport::default());
    engine.add_fixed_systems(heat_step);
    engine.add_fixed_systems(wildfire::wildfire_step);
}

/// Ce qui demande un calcul.
type AnyHeat = Or<(
    With<Heat>,
    With<HeatState>,
    With<HeatSource>,
    With<Spray>,
    With<RoomAir>,
    With<WildfireView>,
)>;

/// Air d'un endroit.
#[derive(Debug, Clone, Copy)]
struct Air {
    kelvin: f64,
    oxygen: f64,
    wind: [f32; 2],
}

/// Pluie de la scène (kg/m²/s).
enum Rain {
    /// La même partout.
    Even(f64),
    /// Averses et orages d'un ciel vivant : chaque lieu a la sienne.
    Local(Box<(LivingSky, CloudCover, Updrafts)>),
}

struct Rooms {
    outside: Air,
    rain: Rain,
    /// Vent réel de la scène (phase 158) : abris et ventilateurs compris.
    field: Option<WindField>,
    rooms: Vec<(Entity, Vec3, RoomAir)>,
}

impl Rooms {
    fn read(world: &mut World) -> Self {
        let mut environments =
            world.query::<(&Environment, Option<&LivingSky>, Option<&Climate>)>();
        let found = environments.iter(world).next();
        let environment = found.map(|(e, ..)| *e);
        let kelvin = found.map_or(Heat::ROOM, |(e, sky, climate)| {
            273.15 + se_seasons::wildfire::FireWeather::now(e, climate, sky).air
        });
        let rain = match found {
            Some((env, Some(sky), _)) => {
                let now = SkyNow::new(sky, env);
                Rain::Local(Box::new((sky.clone(), now.cover, now.updrafts)))
            }
            Some((env, None, _)) => Rain::Even(f64::from(env.rain_rate())),
            None => Rain::Even(0.0),
        };
        let outside = Air {
            kelvin: f64::from(kelvin),
            oxygen: AIR_OXYGEN,
            wind: environment.map_or([0.0; 2], |e| e.wind),
        };
        let mut query = world.query::<(Entity, &RoomAir, &Transform3d)>();
        let mut rooms: Vec<_> = query
            .iter(world)
            .map(|(e, r, t)| (e, t.translation, *r))
            .collect();
        rooms.sort_by_key(|r| r.0);
        let field = world.get_resource::<WindField>().cloned();
        Self {
            outside,
            rain,
            field,
            rooms,
        }
    }

    fn index(&self, point: Vec3) -> Option<usize> {
        self.rooms
            .iter()
            .position(|(_, at, r)| r.contains(*at, point))
    }

    fn air(&self, point: Vec3) -> Air {
        let wind = self.wind(point);
        self.index(point).map_or(
            Air {
                wind,
                ..self.outside
            },
            |i| {
                let room = &self.rooms[i].2;
                Air {
                    kelvin: f64::from(room.temperature),
                    oxygen: f64::from(room.oxygen),
                    wind,
                }
            },
        )
    }

    /// Pluie (kg/m²/s) qui tombe en `point` ; aucune dans une pièce, ni quand il neige.
    fn rain(&self, point: Vec3) -> f64 {
        if self.index(point).is_some() {
            return 0.0;
        }
        match &self.rain {
            Rain::Even(rain) => *rain,
            Rain::Local(state) => {
                let (sky, cover, updrafts) = &**state;
                let now = SkyNow {
                    sky,
                    cover: *cover,
                    updrafts: updrafts.clone(),
                };
                let here = now.sample(f64::from(point.x), f64::from(point.z));
                if here.snowing {
                    0.0
                } else {
                    f64::from(here.rain) / 3600.0
                }
            }
        }
    }

    /// Vent moyen (m/s) au-dessus de `point`, là où montent les flammes. Une pièce n'en a que si
    /// un ventilateur y souffle.
    fn wind(&self, point: Vec3) -> [f32; 2] {
        /// Hauteur (m) d'une flamme courante.
        const FLAME: f32 = 1.0;
        let inside = self.index(point).is_some();
        match &self.field {
            Some(field) => {
                let above = point + Vec3::Y * FLAME;
                // Les murs de la pièce arrêtent le vent, pas ce qui souffle dedans.
                let wind = if inside {
                    field.blown_at(above)
                } else {
                    field.mean_at(above)
                };
                [wind.x, wind.z]
            }
            None if inside => [0.0; 2],
            None => self.outside.wind,
        }
    }
}

/// Part rayonnée par un feu courant.
const RADIANT_SHARE: f64 = 0.3;

/// Tout ce qui flambe dans la scène : les objets en feu, puis les feux posés seuls
/// ([`SmokeFire`]). [`Emitter::heat`] donne ce que chacun envoie sur une face.
#[must_use]
pub fn flames(world: &mut World) -> Vec<Emitter> {
    /// Puissance d'un mètre carré de foyer (W/m²), pour un feu posé sans taille.
    const PER_AREA: f64 = 5.0e5;
    let mut burning = world.query::<(Entity, &Heat, &Transform3d)>();
    let mut found: Vec<(Entity, Vec3, f32, f64)> = burning
        .iter(world)
        .filter(|(_, h, _)| h.burning())
        .map(|(entity, h, t)| {
            let base = t.translation + t.quat() * Vec3::from_array(h.seat);
            let radius = (4.0 * h.extent[0] * h.extent[2] / std::f32::consts::PI)
                .sqrt()
                .max(0.02);
            (entity, base, radius, f64::from(h.power))
        })
        .collect();
    let mut alone = world.query_filtered::<(Entity, &SmokeFire, &Transform3d), Without<Heat>>();
    found.extend(
        alone
            .iter(world)
            .filter(|(_, f, _)| f.enabled && f.power > 0.0)
            .map(|(entity, f, t)| {
                let power = f64::from(f.power) * 1000.0;
                let radius = f
                    .radius
                    .unwrap_or((power / PER_AREA / std::f64::consts::PI).sqrt() as f32);
                (entity, t.translation, radius.max(0.02), power)
            }),
    );
    found.extend(wildfire::hearths(world));
    if found.is_empty() {
        return Vec::new();
    }
    found.sort_by_key(|f| f.0);
    let rooms = Rooms::read(world);
    found
        .into_iter()
        .map(|(entity, base, radius, power)| {
            let wind = rooms.wind(base);
            Emitter::fire(entity, base, radius, power, RADIANT_SHARE, wind)
        })
        .collect()
}

/// Vent moyen (m/s, axes X et Z) qui couche une flamme allumée en `point`.
#[must_use]
pub fn wind_at(world: &mut World, point: Vec3) -> [f32; 2] {
    Rooms::read(world).wind(point)
}

/// Air au point donné : température (K), oxygène, suie (g/m³). Sert aux outils et aux scripts.
#[must_use]
pub fn air_at(world: &mut World, point: Vec3) -> (f64, f64, f32) {
    let rooms = Rooms::read(world);
    let air = rooms.air(point);
    let smoke = rooms.index(point).map_or(0.0, |i| rooms.rooms[i].2.smoke);
    (air.kelvin, air.oxygen, smoke)
}

/// Objet qui peut chauffer.
#[derive(Debug, Clone)]
struct Thing {
    block: Block,
    id: Option<EntityId>,
    material: String,
    soaked: bool,
}

fn things(world: &mut World, shapes: &mut grid::Shapes) -> Vec<Thing> {
    shapes.retain(|e| world.get::<RealMaterial>(e).is_some());
    let mut query = world.query::<(
        Entity,
        Option<&EntityId>,
        &RealMaterial,
        &Transform3d,
        Option<&Collider3d>,
    )>();
    let mut list: Vec<Thing> = query
        .iter(world)
        .filter(|(_, _, _, t, _)| t.translation.is_finite() && t.scale.is_finite())
        .map(|(entity, id, material, t, collider)| Thing {
            block: shapes.block(entity, t, collider),
            id: id.copied(),
            material: material.material.clone(),
            soaked: material.wet,
        })
        .collect();
    // Ordre stable : le même monde donne le même incendie.
    list.sort_by_key(|t| (t.id.map_or(u64::MAX, |i| i.0), t.block.entity));
    list
}

/// Un objet en cours de calcul.
struct Active {
    thing: Thing,
    thermal: Thermal,
    grid: Grid,
    state: HeatState,
    source: Option<HeatSource>,
    exposures: Vec<Exposure>,
    around: Around,
    burn: solid::Burn,
    was_burning: bool,
}

impl Active {
    /// Centre et demi-tailles de la partie en flammes, dans le repère de l'objet.
    fn seat(&self) -> Option<(Vec3, Vec3)> {
        let half = Vec3::from_array(self.grid.step.map(|s| s as f32 / 2.0));
        let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
        for (cell, _) in self.state.burning.iter().enumerate().filter(|b| *b.1) {
            let c = self.grid.center(cell);
            low = low.min(c - half);
            high = high.max(c + half);
        }
        (low.x <= high.x).then(|| ((low + high) / 2.0, (high - low) / 2.0))
    }

    /// Rayon du disque qui couvre autant de sol que le foyer.
    fn fire_radius(&self, half: Vec3) -> f32 {
        let r = self.thing.block.rotation;
        let reach = |axis: Vec3| {
            (r * Vec3::X * half.x).dot(axis).abs()
                + (r * Vec3::Y * half.y).dot(axis).abs()
                + (r * Vec3::Z * half.z).dot(axis).abs()
        };
        (4.0 * reach(Vec3::X) * reach(Vec3::Z) / std::f32::consts::PI)
            .sqrt()
            .max(0.02)
    }

    fn emitter(&self, wind: [f32; 2]) -> Option<Emitter> {
        let entity = self.thing.block.entity;
        if self.burn.power > 0.0
            && let Some((center, half)) = self.seat()
            && let Some(fuel) = &self.thermal.fuel
        {
            return Some(Emitter::fire(
                entity,
                self.thing.block.world(center),
                self.fire_radius(half),
                self.burn.power,
                fuel.radiant.value,
                wind,
            ));
        }
        glow(
            entity,
            self.thing.block.center,
            self.thing.block.radius(),
            self.burn.hottest,
            self.around.air,
            self.thermal.emissivity.value
                * self
                    .grid
                    .sides()
                    .map(|s| {
                        let t = self.thermal.state(self.state.enthalpy[s.cell]).0;
                        (t.powi(4) - self.around.air.powi(4)).max(0.0) * self.grid.area(s.axis)
                    })
                    .sum::<f64>()
                * STEFAN_BOLTZMANN
                * self.thing.block.area_ratio,
        )
    }
}

fn glow(
    entity: Entity,
    base: Vec3,
    radius: f32,
    hottest: f64,
    air: f64,
    radiated: f64,
) -> Option<Emitter> {
    (hottest > RADIANT && radiated > 1.0).then(|| Emitter {
        entity,
        base,
        tip: base,
        radius,
        radiated,
        convected: 0.0,
        most: STEFAN_BOLTZMANN * (hottest.powi(4) - air.powi(4)) / 2.0,
        flame: false,
    })
}

/// Cuve en cours de calcul.
struct ActiveTank {
    entity: Entity,
    id: Option<EntityId>,
    center: Vec3,
    tank: LiquidTank,
    thermals: Vec<Thermal>,
    state: HeatState,
    source: Option<HeatSource>,
    exposure: Exposure,
    burn: tank::TankBurn,
    was_burning: bool,
}

impl ActiveTank {
    fn surface(&self) -> Vec3 {
        let top = self.tank.tops().last().copied().unwrap_or(0.0);
        self.center + Vec3::Y * top
    }
}

/// Système exclusif : un pas de chaleur. Un monde où rien ne chauffe ne coûte rien.
pub fn heat_step(world: &mut World, any: &mut QueryState<(), AnyHeat>) {
    if any.query(world).is_empty() && MoltenPools::of(world).is_none() {
        if world
            .get_resource::<HeatReport>()
            .is_some_and(|r| r.active > 0 || !r.problems.is_empty())
        {
            world.insert_resource(HeatReport::default());
        }
        return;
    }
    let dt = f64::from(world.get_resource::<FixedStep>().map_or(0.05, |s| s.0));
    let mut cache = world.remove_resource::<Cache>().unwrap_or_default();
    cache.refresh(world);
    let mut report = HeatReport::default();
    forget(world);

    let mut rooms = Rooms::read(world);
    // Pas au premier pas : la physique, qui passe après, ne connaît pas encore les murs d'une
    // partie tout juste chargée, et un feu chaufferait à travers eux.
    let exchange = cache.tick % EXCHANGE == 1;
    let things = if exchange || needs_start(world) {
        things(world, &mut cache.shapes)
    } else {
        Vec::new()
    };
    let mut solids = gather(world, &mut cache, &things, &rooms, dt, &mut report);
    let mut tanks = gather_tanks(world, &mut cache, &rooms, &mut report);
    if exchange {
        exchange_heat(
            world,
            &mut cache,
            &things,
            &mut solids,
            &mut tanks,
            &rooms,
            dt,
        );
    }
    spray(world, &mut solids, &mut tanks, dt);

    let moved = se_core::par_map(&solids, 8, |_, a| advance(a, &rooms, dt));
    for (active, (state, burn)) in solids.iter_mut().zip(moved) {
        active.state = state;
        active.burn = burn;
    }
    share_touch(&mut solids);
    for active in &mut tanks {
        let air = rooms.air(active.center);
        let around = Around {
            air: air.kelvin,
            oxygen: air.oxygen,
            wind: f64::from(air.wind[0].hypot(air.wind[1])),
            submerged: 0.0,
        };
        if active.source.as_ref().is_some_and(|s| s.flame) {
            active.exposure.pilot = true;
            active.exposure.radiation = active.exposure.radiation.max(15_000.0);
        }
        let source = active.source.as_ref().map(|s| plain_source(s, 1.0));
        active.burn = tank::step(
            &mut active.state,
            &mut active.tank,
            &active.thermals,
            &active.exposure,
            &around,
            source.as_ref(),
            dt,
        );
    }
    air_rooms(world, &mut rooms, &solids, &tanks, dt);
    let publish = cache.tick.is_multiple_of(PUBLISH);
    // Avant le premier échange, un objet près d'un feu semble au calme : rien n'est oublié.
    let known = cache.tick > 0;
    report.active = solids.len() + tanks.len();
    finish(
        world,
        &mut cache,
        solids,
        &rooms,
        (publish, known),
        dt,
        &mut report,
    );
    finish_tanks(world, tanks, &rooms, (publish, known), dt, &mut report);
    cache.tick += 1;
    world.insert_resource(cache);
    if world.get_resource::<HeatReport>() != Some(&report) {
        world.insert_resource(report);
    }
}

/// Sans `Heat` ou sans matière, plus d'état : annuler une commande éteint le feu et oublie les
/// dégâts.
fn forget(world: &mut World) {
    let mut query = world.query_filtered::<Entity, (With<HeatState>, Without<Heat>)>();
    let orphans: Vec<Entity> = query.iter(world).collect();
    for e in orphans {
        world.entity_mut(e).remove::<HeatState>();
    }
    // L'objet n'a plus de matière (ou la cuve est devenue autre chose) : son feu s'arrête aussi.
    let mut query = world
        .query_filtered::<Entity, (With<HeatState>, Without<RealMaterial>, Without<LiquidTank>)>();
    let bare: Vec<Entity> = query.iter(world).collect();
    for e in bare {
        world
            .entity_mut(e)
            .remove::<(Heat, HeatState, HeatSource)>();
    }
}

/// Un objet attend son premier calcul.
fn needs_start(world: &mut World) -> bool {
    let mut query =
        world.query_filtered::<(), (Or<(With<Heat>, With<HeatSource>)>, Without<HeatState>)>();
    query.iter(world).next().is_some()
}

fn plain_source(s: &HeatSource, cells: f64) -> Source {
    Source {
        power: f64::from(s.power) / cells.max(1.0),
        temperature: s.temperature.map(f64::from),
        face: s.face.map(|f| f.axis()),
        insulated: s.insulated,
    }
}

/// Réunit les objets chauds, en flammes ou qui portent une source.
fn gather(
    world: &mut World,
    cache: &mut Cache,
    fresh: &[Thing],
    rooms: &Rooms,
    dt: f64,
    report: &mut HeatReport,
) -> Vec<Active> {
    let mut query = world.query_filtered::<(
        Entity,
        Option<&EntityId>,
        &RealMaterial,
        &Transform3d,
        Option<&Collider3d>,
        Option<&Heat>,
        Option<&HeatSource>,
        Option<&HeatState>,
    ), (Or<(With<Heat>, With<HeatSource>)>, Without<LiquidTank>)>();
    let mut out = Vec::new();
    for (entity, id, material, t, collider, heat, source, state) in query.iter(world) {
        if !t.translation.is_finite() || !t.scale.is_finite() {
            continue;
        }
        let thermal = match cache.thermal(&material.material) {
            Ok(thermal) => thermal,
            Err(e) => {
                report.problems.insert(e);
                continue;
            }
        };
        let thing = Thing {
            block: cache.shapes.block(entity, t, collider),
            id: id.copied(),
            material: material.material.clone(),
            soaked: material.wet,
        };
        let grid = Grid::new(thing.block.half, thermal.diffusivity(), dt);
        let air = rooms.air(thing.block.center);
        let state = state
            .filter(|s| solid::matches(s, &grid))
            // Une sauvegarde d'avant ce champ n'a pas de matière : elle n'a pas changé.
            .filter(|s| s.material.is_empty() || s.material == thermal.id)
            .cloned()
            .unwrap_or_else(|| {
                let kelvin = heat.map_or(air.kelvin, |h| f64::from(h.temperature));
                solid::start(&grid, &thermal, kelvin, thing.soaked)
            });
        let asleep = source.is_none()
            && !state.burning.contains(&true)
            && state
                .enthalpy
                .iter()
                .all(|h| (thermal.state(*h).0 - air.kelvin).abs() < COLD)
            && cache.exposures.get(&entity).is_none_or(Vec::is_empty);
        if asleep && heat.is_some_and(|h| h.power == 0.0) && fresh.is_empty() {
            continue;
        }
        let was_burning = heat.is_some_and(Heat::burning);
        let exposures = cache
            .exposures
            .remove(&entity)
            .filter(|e| e.len() == state.skin.len())
            .unwrap_or_else(|| vec![Exposure::default(); state.skin.len()]);
        out.push(Active {
            burn: solid::Burn {
                power: heat.map_or(0.0, |h| f64::from(h.power)),
                hottest: heat.map_or(0.0, |h| f64::from(h.surface)),
                ..solid::Burn::default()
            },
            thing,
            thermal,
            grid,
            state,
            source: source.cloned(),
            exposures,
            around: Around {
                air: air.kelvin,
                oxygen: air.oxygen,
                wind: f64::from(air.wind[0].hypot(air.wind[1])),
                submerged: 0.0,
            },
            was_burning,
        });
    }
    out.sort_by_key(|a| (a.thing.id.map_or(u64::MAX, |i| i.0), a.thing.block.entity));
    if let Some(liquids) = world
        .get_resource::<LiquidReport>()
        .filter(|r| !r.bodies.is_empty())
    {
        for a in &mut out {
            if let Some(body) = liquids
                .bodies
                .iter()
                .find(|b| b.id.is_some() && b.id == a.thing.id)
            {
                a.around.submerged = f64::from(body.submerged);
            }
        }
    }
    // Un décor sans corps physique (poutre, clôture) qu'une crue recouvre s'éteint aussi.
    if let Some(basins) = world.get_resource::<Basins>().filter(|b| !b.is_empty()) {
        for a in out.iter_mut().filter(|a| a.around.submerged == 0.0) {
            let block = &a.thing.block;
            let half = block.half_height();
            if let Some(water) = basins.surface_at(block.center) {
                let low = (block.center.y - half).max(water.bed);
                let deep = (water.surface - low) / (block.center.y + half - low).max(1e-4);
                a.around.submerged = f64::from(deep.clamp(0.0, 1.0));
            }
        }
    }
    out
}

fn gather_tanks(
    world: &mut World,
    cache: &mut Cache,
    rooms: &Rooms,
    report: &mut HeatReport,
) -> Vec<ActiveTank> {
    let mut query = world.query_filtered::<(
        Entity,
        Option<&EntityId>,
        &LiquidTank,
        &Transform3d,
        Option<&Heat>,
        Option<&HeatSource>,
        Option<&HeatState>,
    ), Or<(With<Heat>, With<HeatSource>)>>();
    let mut out = Vec::new();
    for (entity, id, tank, t, heat, source, state) in query.iter(world) {
        let thermals: Result<Vec<Thermal>, String> = tank
            .layers
            .iter()
            .map(|l| cache.thermal(&l.liquid))
            .collect();
        let thermals = match thermals {
            Ok(thermals) => thermals,
            Err(e) => {
                report.problems.insert(e);
                continue;
            }
        };
        let air = rooms.air(t.translation);
        let kelvin = heat.map_or(air.kelvin, |h| f64::from(h.temperature));
        let mut state = state
            .filter(|s| s.foam.len() == 1 && s.burning.len() == 1)
            .cloned()
            .unwrap_or_else(|| tank::start(tank, &thermals, kelvin));
        let same = state.liquids.len() == tank.layers.len()
            && tank.layers.iter().enumerate().all(|(i, l)| {
                state.liquids[i] == l.liquid
                    && (state.mass[i] - l.volume * thermals[i].density).abs()
                        < 1e-9 * state.mass[i].max(1.0)
            });
        if !same {
            tank::follow(&mut state, tank, &thermals, air.kelvin);
        }
        let exposure = cache
            .exposures
            .get(&entity)
            .and_then(|e| e.first().copied())
            .unwrap_or_default();
        out.push(ActiveTank {
            entity,
            id: id.copied(),
            center: t.translation,
            tank: tank.clone(),
            thermals,
            state,
            source: source.cloned(),
            exposure,
            burn: tank::TankBurn {
                power: heat.map_or(0.0, |h| f64::from(h.power)),
                ..tank::TankBurn::default()
            },
            was_burning: heat.is_some_and(Heat::burning),
        });
    }
    out.sort_by_key(|a| (a.id.map_or(u64::MAX, |i| i.0), a.entity));
    out
}

/// Qui chauffe qui : rayonnement, flammes et contacts. Un objet froid assez chauffé se réveille.
fn exchange_heat(
    world: &mut World,
    cache: &mut Cache,
    things: &[Thing],
    solids: &mut Vec<Active>,
    tanks: &mut [ActiveTank],
    rooms: &Rooms,
    dt: f64,
) {
    let mut emitters: Vec<Emitter> = Vec::new();
    for a in solids.iter() {
        emitters.extend(a.emitter(rooms.air(a.thing.block.center).wind));
    }
    for t in tanks.iter() {
        if t.burn.power > 0.0 {
            let radiant = t
                .thermals
                .last()
                .and_then(|m| m.fuel.as_ref())
                .map_or(0.3, |f| f.radiant.value);
            let radius = (t.tank.base_area() / std::f64::consts::PI).sqrt() as f32;
            emitters.push(Emitter::fire(
                t.entity,
                t.surface(),
                radius,
                t.burn.power,
                radiant,
                rooms.air(t.center).wind,
            ));
        }
    }
    // Prairies et forêts en feu, de plantation en plantation.
    for (entity, base, radius, power) in wildfire::cells_alight(world) {
        let wind = rooms.wind(base);
        emitters.push(Emitter::fire(
            entity,
            base,
            radius,
            power,
            RADIANT_SHARE,
            wind,
        ));
    }
    // Objets chauds, pour le contact : boîte, découpage et température de chaque cellule.
    let warm: Vec<Warm> = solids.iter().map(Warm::of).collect();
    let sight = Sight::of(world);
    let molten = MoltenPools::of(world);
    let known: HashMap<Entity, usize> = solids
        .iter()
        .enumerate()
        .map(|(i, a)| (a.thing.block.entity, i))
        .collect();

    // Cibles : chaque objet proche d'un feu ou contre un objet chaud.
    let found = se_core::par_map(things, 64, |_, thing| {
        let block = &thing.block;
        let near: Vec<&Emitter> = emitters
            .iter()
            .filter(|e| {
                let reach = e.reach(WAKE) + block.radius();
                (e.entity == block.entity && e.flame)
                    || (e.entity != block.entity
                        && (block.center - (e.base + e.tip) / 2.0).length_squared() < reach * reach)
            })
            .collect();
        let touching: Vec<&Warm> = warm
            .iter()
            .filter(|w| {
                let reach = w.block.radius() + block.radius() + GAP;
                w.block.entity != block.entity
                    && (w.block.center - block.center).length_squared() < reach * reach
            })
            .collect();
        let shore = molten.as_ref().and_then(|m| m.near(block));
        (near, touching, shore)
    });
    let mut targets = Vec::new();
    for (thing, (near, touching, shore)) in things.iter().zip(found) {
        let index = known.get(&thing.block.entity).copied();
        if index.is_none() && near.is_empty() && touching.is_empty() && shore.is_none() {
            continue;
        }
        let Ok(thermal) = cache.thermal(&thing.material) else {
            continue;
        };
        let grid = Grid::new(thing.block.half, thermal.diffusivity(), dt);
        let air = rooms.air(thing.block.center);
        let seen: Vec<bool> = near
            .iter()
            .map(|e| e.entity == thing.block.entity || sight.clear(world, e, &thing.block))
            .collect();
        let lit = shore.is_some_and(|s| sight.clear(world, &s.emitter(), &thing.block));
        targets.push((
            (thing, index, thermal, grid, air),
            (near, seen, touching, shore, lit),
        ));
    }
    // Des centaines de faces par mur : le gros du calcul, sans rien toucher au monde.
    let received = se_core::par_map(&targets, 2, |_, target| {
        let ((thing, index, _, grid, air), (near, seen, touching, shore, lit)) = target;
        let mut wakes = false;
        let exposures: Vec<Exposure> = grid
            .sides()
            .map(|side| {
                let mut out = Exposure::default();
                let point = thing.block.world(grid.side_center(side));
                let normal = thing.block.rotation * side.normal();
                if let (Some(molten), Some(shore)) = (&molten, shore) {
                    molten.heat(shore, *lit, point, normal, &mut out);
                    if out.immersed {
                        wakes = true;
                        return out;
                    }
                }
                for (e, seen) in near.iter().zip(seen) {
                    if e.entity == thing.block.entity {
                        // Ses propres flammes lèchent ce qui est au-dessus du foyer.
                        if e.licks(point, normal) {
                            Emitter::lick(&mut out);
                        }
                        out.pilot = true;
                    } else {
                        e.heat(point, normal, air.kelvin, *seen, &mut out);
                    }
                }
                let from_center =
                    thing.block.rotation * grid.side_center(side) + normal * (GAP / 2.0);
                for w in touching {
                    let probe = w.block.local_of(&thing.block, from_center);
                    if let Some(cell) = w.grid.cell_at(probe, GAP / 2.0) {
                        let mine = grid.volume();
                        let theirs = w.grid.volume();
                        // Le plus finement découpé compte l'échange pour les deux.
                        let counts = index.is_none()
                            || mine < theirs * 0.999
                            || (mine <= theirs * 1.001 && thing.block.entity < w.block.entity);
                        if counts {
                            out.gas = (w.kelvin[cell], w.exchange);
                            out.radiation = 0.0;
                        } else {
                            out.covered = true;
                        }
                    }
                }
                let flux = out.radiation + out.gas.1 * (out.gas.0 - air.kelvin).abs();
                wakes |= flux > WAKE;
                out
            })
            .collect();
        (exposures, wakes)
    });
    for (((thing, index, thermal, grid, air), _), (exposures, wakes)) in
        targets.into_iter().zip(received)
    {
        match index {
            Some(i) => solids[i].exposures = exposures,
            None if wakes && grid.volume() < HUGE => {
                solids.push(Active {
                    state: solid::start(&grid, &thermal, air.kelvin, thing.soaked),
                    thing: thing.clone(),
                    thermal,
                    grid,
                    source: None,
                    exposures,
                    around: Around {
                        air: air.kelvin,
                        oxygen: air.oxygen,
                        wind: f64::from(air.wind[0].hypot(air.wind[1])),
                        submerged: 0.0,
                    },
                    burn: solid::Burn::default(),
                    was_burning: false,
                });
            }
            None => {}
        }
    }
    solids.sort_by_key(|a| (a.thing.id.map_or(u64::MAX, |i| i.0), a.thing.block.entity));
    cache.exposures.clear();
    wake_tanks(world, cache, &emitters);
    for t in tanks {
        t.exposure = cache
            .exposures
            .get(&t.entity)
            .and_then(|e| e.first().copied())
            .unwrap_or_default();
    }
}

/// Une cuve près d'un feu chauffe par sa surface ; un liquide inflammable peut s'y allumer.
fn wake_tanks(world: &mut World, cache: &mut Cache, emitters: &[Emitter]) {
    if emitters.is_empty() {
        return;
    }
    let mut query = world.query::<(Entity, &LiquidTank, &Transform3d, Option<&Heat>)>();
    let mut wake = Vec::new();
    for (entity, tank, t, heat) in query.iter(world) {
        let surface = t.translation + Vec3::Y * tank.tops().last().copied().unwrap_or(0.0);
        let mut out = Exposure::default();
        for e in emitters.iter().filter(|e| e.entity != entity) {
            e.heat(surface, Vec3::Y, f64::from(Heat::ROOM), true, &mut out);
            // Une flamme posée à côté rayonne aussi vers une surface qu'elle ne voit que de biais.
            let near = (e.base - surface).length() < e.radius + (e.tip - e.base).length() + 0.5;
            out.pilot |= e.flame && near;
        }
        if out.radiation > WAKE || out.pilot {
            if heat.is_none() {
                wake.push(entity);
            }
            cache.exposures.insert(entity, vec![out]);
        }
    }
    for entity in wake {
        world.entity_mut(entity).insert(Heat::default());
    }
}

/// Objet chaud vu par ses voisins.
struct Warm {
    block: Block,
    grid: Grid,
    kelvin: Vec<f64>,
    exchange: f64,
}

impl Warm {
    fn of(a: &Active) -> Self {
        let thin = (0..3).map(|i| a.grid.step[i]).fold(f64::INFINITY, f64::min);
        Self {
            block: a.thing.block,
            grid: a.grid,
            kelvin: a
                .state
                .enthalpy
                .iter()
                .map(|h| a.thermal.state(*h).0)
                .collect(),
            exchange: 1.0 / (1.0 / TOUCH + thin / (2.0 * a.thermal.conductivity.value)),
        }
    }
}

/// Ce qui cache un feu : les colliders immobiles et mobiles de la physique.
struct Sight {
    physics: bool,
}

impl Sight {
    fn of(world: &World) -> Self {
        Self {
            physics: world.get_resource::<Physics3d>().is_some(),
        }
    }

    /// `true` si rien ne sépare la flamme et l'objet.
    fn clear(&self, world: &World, e: &Emitter, block: &Block) -> bool {
        let Some(physics) = world.get_resource::<Physics3d>().filter(|_| self.physics) else {
            return true;
        };
        // Trois points de la flamme, pour qu'un objet bas ne cache pas une haute flamme.
        let middle = (e.base + e.tip) / 2.0;
        [middle, e.tip, e.base].into_iter().any(|from| {
            let mut at = from;
            let to = block.center;
            // Les premiers obstacles peuvent être l'objet qui brûle lui-même.
            for _ in 0..3 {
                let way = to - at;
                let hits = physics.cast_rays(&[RayQuery3d {
                    origin: at,
                    dir: way,
                    max_distance: way.length(),
                }]);
                match hits.first().copied().flatten() {
                    None => return true,
                    Some(hit) if hit.entity == block.entity => return true,
                    Some(hit) if hit.entity == e.entity => {
                        at = hit.point + way.normalize_or_zero() * (e.radius.max(0.05));
                        if (at - from).length() >= (to - from).length() {
                            return true;
                        }
                    }
                    Some(_) => return false,
                }
            }
            false
        })
    }
}

/// Eau et mousse versées sur ce qui chauffe.
fn spray(world: &mut World, solids: &mut [Active], tanks: &mut [ActiveTank], dt: f64) {
    let mut query = world.query::<(Entity, &mut Spray, &Transform3d)>();
    let mut jets = Vec::new();
    let mut empty = Vec::new();
    for (entity, mut spray, t) in query.iter_mut(world) {
        if !spray.on || spray.liters_per_minute <= 0.0 {
            continue;
        }
        jets.push((*spray, t.translation));
        let flow = spray.liters_per_minute / 60.0 * dt as f32;
        if let Some(liters) = &mut spray.liters {
            *liters -= flow;
            if *liters <= 0.0 {
                empty.push(entity);
            }
        }
    }
    for (jet, at) in jets {
        let ground = std::f64::consts::PI * f64::from(jet.radius).powi(2);
        // Un litre d'eau pèse un kilogramme, réparti sur le disque couvert.
        let water = f64::from(jet.liters_per_minute) / 60.0 * dt / ground.max(0.01);
        let foam = if jet.agent == SprayAgent::Foam {
            FOAM
        } else {
            0.0
        };
        for a in solids.iter_mut() {
            let block = a.thing.block;
            if (block.center - at).length() > jet.radius + block.radius() {
                continue;
            }
            for cell in 0..a.grid.len() {
                let p = block.world(a.grid.center(cell));
                if (p - at).length() <= jet.radius {
                    solid::wet(&mut a.state, cell, water, foam);
                }
            }
        }
        for t in tanks
            .iter_mut()
            .filter(|t| (t.surface() - at).length() <= jet.radius)
        {
            // L'eau coule sous un liquide plus léger : seule la mousse l'étouffe.
            t.state.foam[0] = t.state.foam[0].max(foam);
        }
    }
    for entity in empty {
        world.despawn(entity);
    }
}

/// Avance un objet, sans toucher au reste du monde.
fn advance(a: &Active, rooms: &Rooms, dt: f64) -> (HeatState, solid::Burn) {
    let mut state = a.state.clone();
    let mut exposures = std::borrow::Cow::Borrowed(&a.exposures);
    let mut source = None;
    if let Some(s) = &a.source {
        if s.flame {
            light(a, s, exposures.to_mut());
        }
        let hit = (0..a.grid.len())
            .filter(|cell| {
                s.face.map(|f| f.axis()).is_none_or(|(axis, positive)| {
                    let last = if positive { a.grid.cells[axis] - 1 } else { 0 };
                    a.grid.place(*cell)[axis] == last
                })
            })
            .count();
        source = Some(plain_source(s, hit as f64));
    }
    let rain = rooms.rain(a.thing.block.center);
    if rain > 0.0 {
        for side in a.grid.sides() {
            let up = (a.thing.block.rotation * side.normal()).y;
            if up > 0.3 {
                solid::wet(&mut state, side.cell, rain * f64::from(up) * dt, 0.0);
            }
        }
    }
    let flame_size = a
        .seat()
        .map_or(0.0, |(_, half)| 2.0 * f64::from(a.fire_radius(half)));
    let burn = solid::step(
        &mut state,
        &a.grid,
        &a.thermal,
        &Input {
            area_ratio: a.thing.block.area_ratio,
            exposures: &exposures,
            around: &a.around,
            source: source.as_ref(),
            flame_size,
        },
        dt,
    );
    (state, burn)
}

/// Petite flamme tenue contre le bas de l'objet, ou contre la face choisie.
fn light(a: &Active, source: &HeatSource, exposures: &mut [Exposure]) {
    let block = &a.thing.block;
    let wanted = source.face.map(|f| f.axis());
    let score = |side: Side| {
        let p = block.world(a.grid.side_center(side)) - block.center;
        // Au bas de l'objet, au milieu de ses faces de côté.
        let aside = Vec3::new(p.x, 0.0, p.z).length();
        -p.y - 0.1 * aside
    };
    let best = a
        .grid
        .sides()
        .enumerate()
        .filter(|(_, s)| wanted.is_none_or(|f| f == (s.axis, s.positive)))
        .fold(None, |best: Option<(usize, f32)>, (i, s)| {
            let score = score(s);
            if best.is_none_or(|b| score > b.1 + 1e-4) {
                Some((i, score))
            } else {
                best
            }
        });
    if let Some(e) = best.and_then(|(i, _)| exposures.get_mut(i)) {
        e.radiation = e.radiation.max(25_000.0);
        hotter(e, (1100.0, 12.0));
        e.pilot = true;
    }
}

/// Rend à chaque voisin la chaleur que l'objet le plus fin lui a prise.
fn share_touch(solids: &mut [Active]) {
    let mut owed: Vec<(usize, usize, f64)> = Vec::new();
    let order: BTreeMap<Entity, usize> = solids
        .iter()
        .enumerate()
        .map(|(i, a)| (a.thing.block.entity, i))
        .collect();
    for a in solids.iter() {
        if a.exposures.iter().all(|e| e.gas.1 == 0.0) {
            continue;
        }
        for ((side, e), joules) in a.grid.sides().zip(&a.exposures).zip(&a.burn.given) {
            if e.gas.1 == 0.0 || *joules == 0.0 || e.pilot {
                continue;
            }
            let block = &a.thing.block;
            let normal = block.rotation * side.normal();
            let from_center = block.rotation * a.grid.side_center(side) + normal * (GAP / 2.0);
            for (entity, i) in &order {
                if *entity == block.entity {
                    continue;
                }
                let other = &solids[*i];
                let far = other.thing.block.radius() + GAP;
                let probe = other.thing.block.local_of(block, from_center);
                if probe.length_squared() > far * far {
                    continue;
                }
                if let Some(cell) = other.grid.cell_at(probe, GAP / 2.0) {
                    owed.push((*i, cell, *joules));
                    break;
                }
            }
        }
    }
    for (i, cell, joules) in owed {
        let a = &mut solids[i];
        let mass = a.thermal.density * a.grid.volume();
        a.state.enthalpy[cell] = (a.state.enthalpy[cell] - joules / mass).max(0.0);
    }
}

/// Chaque pièce prend la chaleur et la fumée de ses feux.
fn air_rooms(
    world: &mut World,
    rooms: &mut Rooms,
    solids: &[Active],
    tanks: &[ActiveTank],
    dt: f64,
) {
    if rooms.rooms.is_empty() {
        return;
    }
    let mut fires = vec![(0.0, 0.0, 0.0); rooms.rooms.len()];
    let mut add = |at: Vec3, power: f64, radiant: f64, soot: f64| {
        if let Some(i) = rooms.index(at) {
            fires[i].0 += power;
            fires[i].1 += power * radiant;
            fires[i].2 += soot;
        }
    };
    let radiant = |t: Option<&Thermal>| {
        t.and_then(|t| t.fuel.as_ref())
            .map_or(0.0, |f| f.radiant.value)
    };
    for a in solids {
        add(
            a.thing.block.center,
            a.burn.power,
            radiant(Some(&a.thermal)),
            a.burn.soot,
        );
    }
    for t in tanks {
        add(
            t.center,
            t.burn.power,
            radiant(t.thermals.last()),
            t.burn.soot,
        );
    }
    let outside = rooms.outside.kelvin;
    for ((entity, _, air), (power, radiated, soot)) in rooms.rooms.iter_mut().zip(fires) {
        let before = *air;
        room::step(air, power, radiated, soot, outside, dt);
        if *air != before
            && let Some(mut stored) = world.get_mut::<RoomAir>(*entity)
        {
            *stored = *air;
        }
    }
}

/// Deux chiffres significatifs : un feu régulier n'envoie rien de neuf aux clients.
fn coarse(x: f64) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let unit = 10f64.powf(x.log10().floor() - 1.0);
    ((x / unit).round() * unit) as f32
}

fn round_to(x: f64, step: f64) -> f32 {
    ((x / step).round() * step) as f32
}

fn send(world: &mut World, id: Option<EntityId>, burning: bool, at: Vec3, power: f64) {
    if let Some(entity) = id {
        world
            .get_resource_or_insert_with(Signals::default)
            .push(Signal::Fire {
                entity,
                burning,
                position: at.to_array(),
                power: power as f32,
            });
    }
}

/// Une flamme d'allumage s'arrête quand l'objet a pris ; une source limitée finit.
fn age_source(world: &mut World, entity: Entity, burning: bool, dt: f64) {
    let Some(mut source) = world.get_mut::<HeatSource>(entity) else {
        return;
    };
    let mut over = source.flame && burning;
    if let Some(seconds) = &mut source.seconds {
        *seconds -= dt as f32;
        over |= *seconds <= 0.0;
    }
    if over {
        world.entity_mut(entity).remove::<HeatSource>();
    }
}

fn finish(
    world: &mut World,
    cache: &mut Cache,
    solids: Vec<Active>,
    rooms: &Rooms,
    (publish, known): (bool, bool),
    dt: f64,
    report: &mut HeatReport,
) {
    for a in solids {
        let entity = a.thing.block.entity;
        let burning = a.state.burning.contains(&true);
        report.burning += usize::from(burning);
        let seat = a.seat();
        let at = seat.map_or(a.thing.block.center, |(c, _)| a.thing.block.world(c));
        if burning != a.was_burning {
            send(world, a.thing.id, burning, at, a.burn.power);
        }
        age_source(world, entity, burning, dt);
        let heat = visible(&a, seat, burning);
        let gone = (heat.remaining <= 0.0
            && !burning
            && a.thermal
                .fuel
                .as_ref()
                .is_some_and(|f| f.residue.value <= 0.25))
            || heat.melted >= 0.98;
        if gone {
            cache.exposures.remove(&entity);
            pour(world, &a);
            world.despawn(entity);
            continue;
        }
        let air = rooms.air(a.thing.block.center).kelvin;
        let quiet = known
            && !burning
            && a.source.is_none()
            && a.state.foam.iter().all(|f| *f <= 0.0)
            && a.exposures
                .iter()
                .all(|e| *e == Exposure::default() || e.covered)
            && a.state
                .enthalpy
                .iter()
                .all(|h| (a.thermal.state(*h).0 - air).abs() < COLD);
        if quiet && heat.remaining >= 1.0 && heat.char <= 0.0 && heat.melted <= 0.0 {
            // Revenu à la normale sans dégât : plus rien à garder.
            world.entity_mut(entity).remove::<(Heat, HeatState)>();
            continue;
        }
        let old = world.get::<Heat>(entity);
        let changed = old.is_none_or(|o| o.burning() != burning) || publish;
        if changed && old != Some(&heat) {
            world.entity_mut(entity).insert(heat);
        }
        if !quiet {
            cache.exposures.insert(entity, a.exposures);
        }
        if world.get::<HeatState>(entity) != Some(&a.state) {
            world.entity_mut(entity).insert(a.state);
        }
    }
}

/// Un glaçon qui finit de fondre remplit la cuve ou grossit l'eau qui coule où il flotte.
fn pour(world: &mut World, a: &Active) {
    if a.thermal.id != "ice" {
        return;
    }
    let inside = world.get_resource::<LiquidReport>().and_then(|r| {
        r.bodies
            .iter()
            .find(|b| b.id.is_some() && b.id == a.thing.id)
            .and_then(|b| b.inside)
    });
    let volume = a.thermal.density * a.grid.volume() * a.grid.len() as f64 / 998.0;
    let Some(entity) = inside.and_then(|id| se_ecs::find_entity(world, id)) else {
        melt_into_flow(world, a.thing.block.center, volume);
        return;
    };
    if world.get::<LiquidFlow>(entity).is_some() {
        melt_into_flow(world, a.thing.block.center, volume);
        return;
    }
    if let Some(mut tank) = world.get_mut::<LiquidTank>(entity)
        && let Some(water) = tank.layers.iter_mut().find(|l| l.liquid == "water")
    {
        water.volume += volume;
    }
}

fn melt_into_flow(world: &mut World, at: Vec3, volume: f64) {
    let mut flows = world.query::<(&LiquidFlow, &mut FlowField)>();
    for (flow, mut field) in flows.iter_mut(world) {
        let fresh = matches!(flow.liquid.as_str(), "water" | "seawater");
        if fresh && field.sample(at).is_some_and(|s| at.y >= s.bed) {
            field.pour(at, 0.0, volume);
            return;
        }
    }
}

/// Ce que voient les joueurs, arrondi pour ne presque rien coûter au réseau.
fn visible(a: &Active, seat: Option<(Vec3, Vec3)>, burning: bool) -> Heat {
    let n = a.grid.len() as f64;
    let states: Vec<(f64, f64)> = a
        .state
        .enthalpy
        .iter()
        .map(|h| a.thermal.state(*h))
        .collect();
    let axis = a.grid.long_axis();
    let slices = a.grid.cells[axis];
    let mut sum = vec![(0.0, 0.0, 0.0_f64); slices];
    for (cell, (kelvin, _)) in states.iter().enumerate() {
        let slot = &mut sum[a.grid.place(cell)[axis]];
        slot.0 += kelvin;
        slot.1 += a.thermal.strength(*kelvin) * a.state.fuel[cell];
        slot.2 += 1.0;
    }
    let strength = sum.iter().map(|s| s.1 / s.2).fold(1.0, f64::min);
    let points = slices.min(8);
    // Des deux bouts vers le milieu : le bout chauffé garde sa vraie température.
    let at = |slice: usize| sum[slice].0 / sum[slice].2;
    let profile: Vec<f32> = (0..points)
        .map(|p| {
            let place = p as f64 * (slices - 1) as f64 / (points - 1).max(1) as f64;
            let low = place as usize;
            let part = place - low as f64;
            let high = (low + 1).min(slices - 1);
            round_to(at(low) * (1.0 - part) + at(high) * part, 5.0)
        })
        .collect();
    let mean = |v: &[f64]| v.iter().sum::<f64>() / n;
    let fuel = a.thermal.fuel.is_some();
    let scale = |v: Vec3| v.to_array().map(|x| (x * 100.0).round() / 100.0);
    let (center, half) = seat.unwrap_or_default();
    Heat {
        temperature: round_to(states.iter().map(|s| s.0).sum::<f64>() / n, 0.5),
        surface: round_to(a.burn.hottest, 5.0),
        profile: if points > 1 { profile } else { Vec::new() },
        // Une flamme naissante compte déjà comme un feu.
        power: if burning {
            coarse(a.burn.power.max(1.0))
        } else {
            0.0
        },
        soot: coarse(a.burn.soot),
        steam: coarse(if a.burn.steam > 1e-6 {
            a.burn.steam
        } else {
            0.0
        }),
        seat: scale(center),
        extent: scale(half),
        char: if fuel {
            let burnt = a.state.fuel.iter().filter(|f| **f < 1.0).count() as f64 / n;
            round_to(burnt, 0.02)
        } else {
            0.0
        },
        remaining: if fuel {
            let left = mean(&a.state.fuel);
            // Jamais 0 tant qu'il reste quelque chose, jamais 1 dès que ça a brûlé.
            if left <= 1e-3 {
                0.0
            } else {
                round_to(left, 0.01).clamp(0.01, if left < 1.0 { 0.99 } else { 1.0 })
            }
        } else {
            1.0
        },
        strength: round_to(strength, 0.01),
        melted: round_to(states.iter().map(|s| s.1).sum::<f64>() / n, 0.01),
    }
}

fn finish_tanks(
    world: &mut World,
    tanks: Vec<ActiveTank>,
    rooms: &Rooms,
    (publish, known): (bool, bool),
    dt: f64,
    report: &mut HeatReport,
) {
    for t in tanks {
        let burning = t.state.burning.first().copied().unwrap_or(false);
        report.burning += usize::from(burning);
        if burning != t.was_burning {
            send(world, t.id, burning, t.surface(), t.burn.power);
        }
        age_source(world, t.entity, burning, dt);
        let [x, _, z] = t.tank.size;
        let top = t.tank.tops().last().copied().unwrap_or(0.0);
        let heat = Heat {
            temperature: round_to(t.burn.kelvin, 0.1),
            surface: round_to(t.burn.kelvin, 0.1),
            power: if burning {
                coarse(t.burn.power.max(1.0))
            } else {
                0.0
            },
            soot: coarse(t.burn.soot),
            steam: coarse(t.burn.steam),
            seat: [0.0, (top * 100.0).round() / 100.0, 0.0],
            extent: if burning {
                [x / 2.0, 0.0, z / 2.0]
            } else {
                [0.0; 3]
            },
            melted: round_to(t.burn.melted, 0.01),
            ..Heat::default()
        };
        let air = rooms.air(t.center).kelvin;
        let quiet = known
            && !burning
            && t.source.is_none()
            && t.state.foam.iter().all(|f| *f <= 0.0)
            && t.exposure == Exposure::default()
            && (t.burn.kelvin - air).abs() < COLD;
        if world.get::<LiquidTank>(t.entity) != Some(&t.tank) {
            world.entity_mut(t.entity).insert(t.tank);
        }
        if quiet {
            world.entity_mut(t.entity).remove::<(Heat, HeatState)>();
            continue;
        }
        let old = world.get::<Heat>(t.entity);
        let changed = old.is_none_or(|o| o.burning() != burning) || publish;
        if changed && old != Some(&heat) {
            world.entity_mut(t.entity).insert(heat);
        }
        if world.get::<HeatState>(t.entity) != Some(&t.state) {
            world.entity_mut(t.entity).insert(t.state);
        }
    }
}
