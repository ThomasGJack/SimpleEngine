//! Un pas de tous les gaz de la scène.

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy_ecs::entity::Entity;
use bevy_ecs::query::{Or, QueryState, With, Without};
use bevy_ecs::resource::Resource;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::world::World;
use glam::Vec3;
use se_audio::contact::{Explosion, WorldRub, WorldSounds, jet_noise};
use se_command::{MatterLibrary, Noise, Noises, Signal, Signals};
use se_core::{Engine, FixedStep, SceneLoads, SessionHooks};
use se_destruction::structure::bearing;
use se_destruction::structure::step::Structures;
use se_destruction::{Blow, Breakable, Ruins};
use se_ecs::{
    AttachedTo, EntityId, GasBlast, GasFlame, GasLink, GasPart, GasPiston, GasVolume, RoomAir,
    SmokeFire, Transform3d, WindSource, WindSourceKind,
};
use se_heat::Emitter;
use se_matter::{Gas, GasMix, Library};
use se_physics::{
    BodyKind, Collider3d, ExternalForce3d, JointKind, JointMotor, Joints3d, KinematicMass,
    Physics3d, Physics3dConfig, QueryFilter3d, RayQuery3d, RigidBody3d,
};
use se_wind::Airfoil;
use serde::Serialize;

use crate::blast::{FRONT_SPEED, TNT, shock};
use crate::flow::as_fan;
use crate::network::{Cell, Flame, Opening, Passed, advance};
use crate::outside::{air_density, air_pressure, air_temperature};
use crate::shell::{burst_pressure, collapse_pressure, warm};

/// Sous-pas par tick quand un gaz bouge, et au repos.
const STEPS: (usize, usize) = (24, 1);
/// Part de la chaleur d'un gaz qui brûle à l'air libre passée dans l'onde de choc.
const OPEN_YIELD: f64 = 0.05;
/// Surpression (Pa) sous laquelle une onde ne pousse plus rien.
const FAINT_SHOCK: f64 = 500.0;
/// Vitesse (m/s) d'un vérin à air sans charge.
const AIR_SPEED: f32 = 1.0;
/// Vitesse (m/s) la plus forte qu'une onde donne à un objet.
const FASTEST: f64 = 150.0;
/// Poussée (N) sous laquelle un jet ne fait pas de vent.
const FAINT_JET: f64 = 0.05;
/// Explosions gardées dans le rapport.
const RECENT: usize = 8;

/// Débit d'une ouverture au dernier tick.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LinkFlow {
    /// Ouverture.
    pub id: EntityId,
    /// Gaz qui passe (kg/s) ; négatif : de `to` vers `from`.
    pub mass_flow: f64,
    /// Vitesse à la sortie (m/s).
    pub speed: f64,
    /// Le gaz sort à la vitesse du son.
    pub sonic: bool,
    /// Volume échangé à pression égale (m³/s).
    pub mixing: f64,
}

/// Objet atteint par une onde de choc.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BlastHit {
    /// Objet.
    pub id: EntityId,
    /// Distance (m).
    pub distance: f32,
    /// Surpression (Pa).
    pub pressure: f32,
    /// Vitesse reçue (m/s) ; 0 pour un objet qui ne bouge pas.
    pub speed: f32,
    /// Un mur l'abritait.
    pub sheltered: bool,
}

/// Explosion récente.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BlastReport {
    /// D'où elle part.
    pub id: EntityId,
    /// `explosion`, `burst` ou `implosion`.
    pub kind: &'static str,
    /// Centre (m).
    pub position: [f32; 3],
    /// Énergie (J).
    pub energy: f64,
    /// Écart de pression (Pa) quand la paroi a cédé ; 0 pour une charge.
    pub pressure: f64,
    /// Objets atteints.
    pub hits: Vec<BlastHit>,
}

/// Ressource d'observation, refaite à chaque tick.
#[derive(Resource, Debug, Clone, Default, PartialEq, Serialize)]
pub struct GasReport {
    /// Ouvertures.
    pub flows: Vec<LinkFlow>,
    /// Dernières explosions, de la plus ancienne à la plus récente.
    pub blasts: Vec<BlastReport>,
    /// Ce qui empêche un calcul, avec le remède.
    pub problems: Vec<String>,
}

/// Onde de choc qui s'éloigne.
#[derive(Debug, Clone)]
struct Wave {
    id: EntityId,
    center: Vec3,
    energy: f64,
    /// Rayon du volume qui a éclaté : la distance se mesure depuis sa surface.
    inner: f32,
    front: f32,
    report: usize,
}

/// Boule de feu et sa fumée : au-delà (s), il n'en reste rien.
const FIREBALL_SECONDS: f32 = 30.0;

/// Bibliothèque, gaz déjà lus et mémoire courte du calcul.
#[derive(Resource, Default)]
struct Cache {
    library: Option<Library>,
    gases: BTreeMap<String, Result<Arc<Gas>, String>>,
    /// Place laissée au gaz par les pistons au tick précédent.
    places: BTreeMap<EntityId, f64>,
    waves: Vec<Wave>,
    /// Boules de feu posées ici, avec le temps qu'il leur reste (s).
    fireballs: Vec<(Entity, SmokeFire, f32)>,
    /// Charges seules, à retirer du monde après leur boule de feu.
    vanishing: Vec<Entity>,
    /// Ouvertures dont le jet pousse l'air.
    jets: Vec<Entity>,
    /// Quelque chose a bougé au dernier tick.
    moving: bool,
    seen: u64,
    /// Scène à laquelle appartiennent les ondes et les places.
    scene: SceneLoads,
}

impl Cache {
    fn refresh(&mut self, world: &World) -> Option<Library> {
        let changed = world
            .get_resource_ref::<MatterLibrary>()
            .is_some_and(|l| bevy_ecs::change_detection::DetectChanges::is_changed(&l));
        if self.library.is_none() || changed {
            self.gases.clear();
            self.library = MatterLibrary::of(world).ok();
        }
        self.library.clone()
    }

    fn gas(&mut self, name: &str) -> Result<Arc<Gas>, String> {
        if let Some(known) = self.gases.get(name) {
            return known.clone();
        }
        let found = self
            .library
            .as_ref()
            .ok_or_else(|| "bibliothèque de matériaux illisible".to_owned())
            .and_then(|l| l.gas(name).map_err(|e| e.to_string()));
        self.gases.insert(name.to_owned(), found.clone());
        found
    }

    fn mix(&mut self, parts: &[GasPart]) -> Result<GasMix, String> {
        let mut mix = GasMix::default();
        for part in parts {
            let gas = self.gas(&part.gas)?;
            if part.mass.is_finite() && part.mass > 0.0 {
                mix.add(&gas, part.mass / gas.molar_mass);
            }
        }
        Ok(mix)
    }
}

/// Installe les gaz. À appeler après les liquides, avant le vent et la physique 3D.
pub fn install_gas(engine: &mut Engine) {
    engine.world.insert_resource(Cache::default());
    engine.world.insert_resource(GasReport::default());
    engine
        .world
        .get_resource_or_insert_with(SessionHooks::default)
        .reset("gas", |world, _| {
            world.insert_resource(Cache::default());
            world.insert_resource(GasReport::default());
        });
    engine.add_fixed_systems(
        gas_step
            .after(se_liquid::liquid_step)
            .after(se_heat::heat_step)
            .before(se_wind::wind_step)
            .before(se_physics::physics3d_step),
    );
}

/// Écarts de pression (Pa) qui font éclater la paroi, puis qui l'écrasent.
fn walls(volume: &GasVolume, library: &Library) -> Result<Option<(f64, f64)>, String> {
    let burst = burst_pressure(volume, library)?;
    Ok(burst.zip(collapse_pressure(volume, library)?))
}

type AnyGas = Or<(
    With<GasVolume>,
    With<GasLink>,
    With<GasPiston>,
    With<GasBlast>,
)>;

/// Volume placé dans la scène.
struct Placed {
    entity: Entity,
    id: EntityId,
    t: Transform3d,
    volume: GasVolume,
}

impl Placed {
    fn holds(&self, p: Vec3) -> bool {
        let local = self.t.quat().inverse() * (p - self.t.translation);
        let half = Vec3::from(self.volume.size) / 2.0;
        let q = local.abs() / half.max(Vec3::splat(1e-6));
        match self.volume.shape {
            se_ecs::GasShape::Box => q.max_element() <= 1.0,
            se_ecs::GasShape::Cylinder => q.y <= 1.0 && q.x.hypot(q.z) <= 1.0,
            se_ecs::GasShape::Sphere => q.length() <= 1.0,
        }
    }
}

/// Ce qui entoure un point : une pièce, l'air libre ou un liquide.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Surroundings {
    /// Volume de gaz qui contient le point.
    pub inside: Option<EntityId>,
    /// Liquide autour du point.
    pub liquid: Option<String>,
    /// Profondeur sous la surface (m).
    pub depth: f32,
    /// Pression absolue (Pa).
    pub pressure: f64,
    /// Température (K).
    pub temperature: f64,
    /// Densité du gaz ambiant (kg/m³).
    pub density: f64,
}

fn placed_volumes(world: &mut World) -> Vec<Placed> {
    let mut query = world.query::<(Entity, &EntityId, &GasVolume, &Transform3d)>();
    let mut out: Vec<Placed> = query
        .iter(world)
        .filter(|(_, _, v, t)| {
            t.translation.is_finite() && v.capacity().is_finite() && v.capacity() > 0.0
        })
        .map(|(entity, id, volume, t)| Placed {
            entity,
            id: *id,
            t: *t,
            volume: volume.clone(),
        })
        .collect();
    out.sort_by_key(|v| v.id);
    out
}

/// Plus petite pièce fermée qui contient `p`.
fn room_at(volumes: &[Placed], p: Vec3, except: Option<EntityId>, larger: f64) -> Option<usize> {
    volumes
        .iter()
        .enumerate()
        .filter(|(_, v)| {
            Some(v.id) != except
                && !v.volume.burst
                && !v.volume.flexible
                && v.volume.capacity() > larger
                && v.holds(p)
        })
        .min_by(|a, b| a.1.volume.capacity().total_cmp(&b.1.volume.capacity()))
        .map(|(i, _)| i)
}

fn open_air(world: &mut World, p: Vec3) -> Surroundings {
    let depth = se_liquid::liquid_depth(world, p);
    let altitude = f64::from(depth.as_ref().map_or(p.y, |d| d.surface));
    let standard = air_temperature(altitude);
    // Air d'une pièce en feu (phase 154) : même pression, plus chaud.
    let mut rooms = world.query::<(&RoomAir, &Transform3d)>();
    let temperature = rooms
        .iter(world)
        .find(|(r, t)| r.contains(t.translation, p))
        .map_or(standard, |(r, _)| f64::from(r.temperature).max(1.0));
    Surroundings {
        inside: None,
        pressure: air_pressure(altitude) + depth.as_ref().map_or(0.0, |d| d.pressure),
        temperature,
        density: air_density(altitude) * standard / temperature,
        depth: depth.as_ref().map_or(0.0, |d| d.depth),
        liquid: depth.map(|d| d.liquid),
    }
}

/// Pression, température et densité en un point de la scène.
pub fn surroundings(world: &mut World, p: Vec3) -> Surroundings {
    around(world, p, None)
}

/// Comme [`surroundings`], en ignorant le volume `except`.
pub(crate) fn around(world: &mut World, p: Vec3, except: Option<EntityId>) -> Surroundings {
    let volumes = placed_volumes(world);
    let larger = except
        .and_then(|id| volumes.iter().find(|v| v.id == id))
        .map_or(0.0, |v| v.volume.capacity());
    let Some(room) = room_at(&volumes, p, except, larger) else {
        return open_air(world, p);
    };
    let room = &volumes[room];
    let mut cache = world.remove_resource::<Cache>().unwrap_or_default();
    let _ = cache.refresh(world);
    let mix = cache.mix(&room.volume.contents).unwrap_or_default();
    world.insert_resource(cache);
    let cell = Cell::new(mix, room.volume.temperature, room.volume.capacity());
    Surroundings {
        inside: Some(room.id),
        liquid: None,
        depth: 0.0,
        pressure: cell.pressure(),
        temperature: cell.kelvin,
        density: cell.density(),
    }
}

/// Paroi qui vient de céder.
struct Rupture {
    index: usize,
    kind: &'static str,
    energy: f64,
    pressure: f64,
    /// Combustible pas encore brûlé (kg).
    fuel: f64,
}

/// Système exclusif : un pas de tous les gaz. Une scène sans gaz ne coûte rien.
pub fn gas_step(world: &mut World, any: &mut QueryState<(), AnyGas>) {
    let scene = world.get_resource().copied().unwrap_or_default();
    if world
        .get_resource::<Cache>()
        .is_some_and(|c| c.scene != scene)
    {
        // Une explosion ne souffle pas la scène suivante.
        world.insert_resource(Cache {
            scene,
            ..Cache::default()
        });
        world.insert_resource(GasReport::default());
    }
    let waves = world
        .get_resource::<Cache>()
        .is_some_and(|c| !(c.waves.is_empty() && c.jets.is_empty() && c.fireballs.is_empty()));
    if any.query(world).is_empty() && !waves {
        if world
            .get_resource::<GasReport>()
            .is_some_and(|r| *r != GasReport::default())
        {
            world.insert_resource(GasReport::default());
        }
        return;
    }
    let Some(mut cache) = world.remove_resource::<Cache>() else {
        return;
    };
    let dt = f64::from(world.get_resource::<FixedStep>().map_or(0.05, |s| s.0));
    let gravity = world
        .get_resource::<Physics3dConfig>()
        .map_or(se_physics::DEFAULT_GRAVITY_3D, |c| c.gravity);
    let mut report = GasReport {
        blasts: world
            .remove_resource::<GasReport>()
            .map(|r| r.blasts)
            .unwrap_or_default(),
        ..GasReport::default()
    };
    if let Some(library) = cache.refresh(world) {
        exchange_all(world, &mut cache, &library, gravity, dt, &mut report);
    }
    fade_fireballs(world, &mut cache, dt as f32);
    light_charges(world, &mut cache, &mut report);
    push_waves(world, &mut cache, dt as f32, &mut report);
    // Les ondes en route gardent leur place dans la liste.
    if cache.waves.is_empty() && report.blasts.len() > RECENT {
        let old = report.blasts.len() - RECENT;
        report.blasts.drain(..old);
    }
    report.problems.sort();
    report.problems.dedup();
    world.insert_resource(cache);
    world.insert_resource(report);
}

/// Tous les volumes, leurs ouvertures et leurs vérins.
#[allow(clippy::too_many_lines)]
fn exchange_all(
    world: &mut World,
    cache: &mut Cache,
    library: &Library,
    gravity: Vec3,
    dt: f64,
    report: &mut GasReport,
) {
    let mut volumes = placed_volumes(world);
    let index: BTreeMap<EntityId, usize> =
        volumes.iter().enumerate().map(|(i, v)| (v.id, i)).collect();
    let extensions = read_pistons(world, &index, report);

    let mut cells = Vec::with_capacity(volumes.len() * 2);
    for v in &volumes {
        let mix = match cache.mix(&v.volume.contents) {
            Ok(mix) => mix,
            Err(e) => {
                report.problems.push(format!("volume {} : {e}", v.id));
                GasMix::default()
            }
        };
        let place = v.volume.capacity();
        let mut cell = Cell::new(mix, v.volume.temperature.max(1.0), place);
        cell.flexible = v.volume.flexible;
        cell.heating = f64::from(v.volume.heating);
        cell.flame = v.volume.flame.map(|f| Flame {
            burnt: f.burnt,
            kept: f.yield_share,
            expansion: f.expansion,
        });
        cells.push(cell);
    }
    let air = match cache.gas("air") {
        Ok(air) => air,
        Err(e) => {
            report.problems.push(e);
            return;
        }
    };
    let outside = |s: &Surroundings| {
        let mut mix = GasMix::default();
        mix.add(&air, s.density / air.molar_mass);
        Cell::outside(mix, s.temperature, s.pressure, s.liquid.is_some())
    };
    // Autour de chaque volume : une pièce plus grande, ou dehors.
    let mut wraps = Vec::with_capacity(volumes.len());
    for (i, v) in volumes.iter().enumerate() {
        let wrap = room_at(&volumes, v.t.translation, Some(v.id), v.volume.capacity())
            .unwrap_or_else(|| {
                cells.push(outside(&open_air(world, v.t.translation)));
                cells.len() - 1
            });
        wraps.push(wrap);
        if v.volume.burst {
            let mut open = cells[wrap].clone();
            open.infinite = true;
            cells[i] = open;
        }
    }
    let flames = se_heat::flames(world);
    for (i, v) in volumes.iter_mut().enumerate() {
        let (pressure, mut kelvin) = (cells[wraps[i]].pressure(), cells[wraps[i]].kelvin);
        let cell = &mut cells[i];
        if cell.infinite {
            continue;
        }
        cell.around = pressure;
        if let Some(extra) = extensions.get(&i) {
            let place = v.volume.capacity() + extra;
            let before = cache.places.insert(v.id, place).unwrap_or(place);
            cell.volume = before;
            cell.capacity = before;
            cell.settle();
            cell.stretch(place);
        } else {
            cell.settle();
        }
        if v.volume.insulated {
            continue;
        }
        let mut area = v.volume.area();
        let wet = (cell.state.liquid_volume / cell.volume).clamp(0.0, 1.0);
        let near = (cell.kelvin, kelvin, wet);
        match warm(&v.volume, &v.t, &flames, library, near, dt) {
            Ok(warmed) => {
                if let Some(wall) = warmed.kelvin {
                    kelvin = f64::from(wall);
                    area *= 1.0 - wet;
                    cell.heating += warmed.into_liquid;
                }
                if let Some(shell) = &mut v.volume.shell {
                    shell.temperature = warmed.kelvin;
                }
            }
            Err(e) => report.problems.push(format!("volume {} : {e}", v.id)),
        }
        cell.wall = Some((kelvin, area));
    }
    let links = read_links(world, &index, &volumes, &mut cells, outside, report);
    let fires = fires(&flames, &volumes, &cells);
    for i in fires {
        if cells[i].flame.is_none() && !cells[i].infinite {
            cells[i].flame = Flame::light(&cells[i].mix, library, cells[i].volume, cells[i].kelvin);
        }
    }

    let limits: Vec<Option<(f64, f64)>> = volumes
        .iter()
        .map(|v| match walls(&v.volume, library) {
            Ok(limits) => limits,
            Err(e) => {
                report.problems.push(format!("volume {} : {e}", v.id));
                None
            }
        })
        .collect();
    let openings: Vec<Opening> = links.iter().map(|l| l.opening).collect();
    let mut ruptures: Vec<Rupture> = Vec::new();
    let steps = if cache.moving || cells.iter().any(|c| c.flame.is_some()) {
        STEPS.0
    } else {
        STEPS.1
    };
    let count = volumes.len();
    let passed = advance(
        &mut cells,
        &openings,
        library,
        f64::from(gravity.length()),
        dt,
        steps,
        |cells| {
            for i in 0..count {
                if cells[i].infinite {
                    continue;
                }
                cells[i].around = cells[wraps[i]].pressure();
                let gap = cells[i].pressure() - cells[i].around;
                if limits[i].is_some_and(|(burst, crush)| gap > burst || -gap > crush) {
                    ruptures.push(give_way(cells, i, wraps[i], gap, library));
                }
            }
        },
    );
    cache.moving = passed.iter().any(|p| p.jet.mass_flow != 0.0)
        || volumes.iter().any(|v| v.volume.heating != 0.0)
        || !extensions.is_empty()
        || !cache.waves.is_empty();
    // Une vanne qui s'ouvre se voit au tick suivant : le premier pas est grossier mais stable.
    let seen = openings.iter().fold(0u64, |h, o| {
        (h ^ o.diameter.to_bits()).wrapping_mul(0x0100_0000_01b3)
    });
    cache.moving |= std::mem::replace(&mut cache.seen, seen) != seen;

    for rupture in &ruptures {
        volumes[rupture.index].volume.burst = true;
    }
    for (i, v) in volumes.iter().enumerate() {
        write_volume(world, v, &cells[i]);
        push_body(world, v, &cells[i], &cells[wraps[i]], gravity);
    }
    blow(world, cache, &links, &passed, &cells, &volumes, report);
    drive_pistons(world, &index, &cells);
    for r in ruptures {
        let v = &volumes[r.index];
        if r.fuel > 1e-3 && world.get::<SmokeFire>(v.entity).is_none() {
            let mut fire = SmokeFire::explosion(r.fuel as f32);
            fire.on_ground = false;
            show_fireball(world, cache, v.entity, fire);
        }
        let inner = (v.volume.capacity() * 0.75 / std::f64::consts::PI).cbrt() as f32;
        start_wave(
            world,
            cache,
            report,
            (v.id, r.kind, v.t.translation),
            (r.energy, r.pressure, inner),
        );
    }
}

/// La paroi cède : le gaz rejoint ce qui l'entoure.
fn give_way(cells: &mut [Cell], i: usize, wrap: usize, gap: f64, library: &Library) -> Rupture {
    let cell = cells[i].clone();
    let mut open = cells[wrap].clone();
    open.infinite = true;
    open.flame = None;
    cells[i] = open;
    if !cells[wrap].infinite {
        for (gas, n) in cell.mix.parts() {
            cells[wrap].mix.add(gas, *n);
        }
        cells[wrap].energy += cell.energy;
        cells[wrap].settle();
    }
    let mut energy = gap.abs() * cell.volume;
    let mut fuel = 0.0;
    if gap > 0.0 {
        // Énergie de Brode : ce que le gaz rend en retombant à la pression de dehors.
        energy /= cell.mix.gamma(cell.kelvin) - 1.0;
        if cell.flame.is_some()
            && let Ok(Some((_, heat))) = cell.mix.react(library, 1.0)
        {
            energy += heat * OPEN_YIELD;
            fuel = cell
                .mix
                .parts()
                .iter()
                .filter(|(g, _)| g.fuel.is_some())
                .map(|(g, n)| g.molar_mass * n)
                .sum();
        }
    }
    Rupture {
        index: i,
        kind: match (gap > 0.0, cell.flame.is_some()) {
            (false, _) => "implosion",
            (true, true) => "explosion",
            (true, false) => "burst",
        },
        energy,
        pressure: gap,
        fuel,
    }
}

struct LinkedOpening {
    entity: Entity,
    id: EntityId,
    t: Transform3d,
    /// Volume de départ.
    from: Option<usize>,
    opening: Opening,
}

fn read_links(
    world: &mut World,
    index: &BTreeMap<EntityId, usize>,
    volumes: &[Placed],
    cells: &mut Vec<Cell>,
    outside: impl Fn(&Surroundings) -> Cell,
    report: &mut GasReport,
) -> Vec<LinkedOpening> {
    let mut query = world.query::<(Entity, &EntityId, &GasLink, &Transform3d)>();
    let mut links: Vec<(Entity, EntityId, GasLink, Transform3d)> = query
        .iter(world)
        .filter(|(.., t)| t.translation.is_finite())
        .map(|(e, id, link, t)| (e, *id, *link, *t))
        .collect();
    links.sort_by_key(|l| l.1);
    let mut out = Vec::with_capacity(links.len());
    'links: for (entity, id, link, t) in links {
        let mut ends = [0; 2];
        for (slot, (wanted, other)) in ends
            .iter_mut()
            .zip([(link.from, link.to), (link.to, link.from)])
        {
            *slot = match wanted {
                Some(volume) => match index.get(&volume) {
                    Some(i) => *i,
                    None => {
                        report.problems.push(format!(
                            "ouverture {id} : le volume {volume} n'existe pas ou n'a pas de composant « GasVolume »"
                        ));
                        continue 'links;
                    }
                },
                None => room_at(volumes, t.translation, other, 0.0).unwrap_or_else(|| {
                    cells.push(outside(&open_air(world, t.translation)));
                    cells.len() - 1
                }),
            };
        }
        out.push(LinkedOpening {
            entity,
            id,
            t,
            from: link.from.and_then(|v| index.get(&v).copied()),
            opening: Opening {
                ends: (ends[0], ends[1]),
                diameter: f64::from(link.diameter.max(0.0))
                    * f64::from(link.open.clamp(0.0, 1.0)).sqrt(),
                length: f64::from(link.length.max(0.0)),
                one_way: link.one_way,
                pump: link.pump.map(|p| {
                    let flow = if p.on { p.flow.max(0.0) } else { 0.0 };
                    (f64::from(flow), f64::from(p.max_pressure.max(0.0)))
                }),
            },
        });
    }
    out
}

/// Volumes inflammables où brûle déjà un feu.
fn fires(flames: &[Emitter], volumes: &[Placed], cells: &[Cell]) -> Vec<usize> {
    let ready: Vec<usize> = (0..volumes.len())
        .filter(|i| cells[*i].flame.is_none() && cells[*i].mix.explosive())
        .collect();
    ready
        .into_iter()
        .filter(|i| {
            let volume = &volumes[*i];
            flames
                .iter()
                .any(|f| volume.holds(f.base) || volume.holds(f.tip))
        })
        .collect()
}

fn write_volume(world: &mut World, placed: &Placed, cell: &Cell) {
    let mut next = placed.volume.clone();
    if cell.infinite {
        next.contents.clear();
        next.flame = None;
        next.heating = 0.0;
        next.pressure = cell.pressure();
        next.temperature = cell.kelvin;
    } else {
        next.contents = cell
            .mix
            .parts()
            .iter()
            .filter(|(_, n)| *n > 1e-15)
            .map(|(g, n)| GasPart {
                gas: g.id.clone(),
                mass: n * g.molar_mass,
            })
            .collect();
        next.temperature = cell.kelvin;
        next.pressure = cell.pressure();
        next.flame = cell.flame.map(|f| GasFlame {
            burnt: f.burnt,
            yield_share: f.kept,
            expansion: f.expansion,
        });
    }
    let Ok(mut entity) = world.get_entity_mut(placed.entity) else {
        return;
    };
    if next.flexible {
        inflate(&mut entity, &next, cell);
    }
    if let Some(mut slot) = entity.get_mut::<GasVolume>()
        && *slot != next
    {
        *slot = next;
    }
}

/// Un ballon change de taille avec son gaz ; le poids de l'enveloppe reste le même.
fn inflate(entity: &mut bevy_ecs::world::EntityWorldMut<'_>, volume: &GasVolume, cell: &Cell) {
    let share = if volume.burst {
        0.25
    } else {
        (cell.volume / volume.capacity()).cbrt().clamp(0.25, 1.0) as f32
    };
    let wanted = Vec3::from(volume.size) * share;
    let Some(mut t) = entity.get_mut::<Transform3d>() else {
        return;
    };
    let before = t.scale;
    if (wanted - before).abs().max_element() <= 0.005 * before.abs().max_element() {
        return;
    }
    t.scale = wanted;
    let ratio = (before.x * before.y * before.z / (wanted.x * wanted.y * wanted.z)).abs();
    if ratio.is_finite()
        && ratio > 0.0
        && let Some(mut collider) = entity.get_mut::<Collider3d>()
    {
        collider.density *= ratio;
    }
}

fn add_force(world: &mut World, entity: Entity, force: Vec3, torque: Vec3, awake: bool) {
    if !(force.is_finite() && torque.is_finite()) {
        return;
    }
    if let Ok(mut e) = world.get_entity_mut(entity) {
        if !e.contains::<ExternalForce3d>() {
            e.insert(ExternalForce3d::default());
        }
        if let Some(mut external) = e.get_mut::<ExternalForce3d>() {
            external.add(force, torque);
            external.settling |= awake;
        }
    }
}

fn is_dynamic(world: &World, entity: Entity) -> bool {
    world
        .get::<RigidBody3d>(entity)
        .is_some_and(|b| b.kind == BodyKind::Dynamic)
}

/// Poids du gaz, et poussée de l'air déplacé (celle d'un liquide vient de `se_liquid`).
fn push_body(world: &mut World, placed: &Placed, cell: &Cell, wrap: &Cell, gravity: Vec3) {
    if cell.infinite || !is_dynamic(world, placed.entity) {
        return;
    }
    let displaced = if wrap.liquid {
        0.0
    } else {
        wrap.density() * cell.volume
    };
    let force = gravity * (cell.mix.mass() - displaced) as f32;
    let moving = world
        .get::<RigidBody3d>(placed.entity)
        .is_some_and(|b| b.velocity.length() > 0.01);
    add_force(world, placed.entity, force, Vec3::ZERO, moving);
}

/// Jets : débit dans le rapport, vent devant l'ouverture, recul du réservoir.
fn blow(
    world: &mut World,
    cache: &mut Cache,
    links: &[LinkedOpening],
    passed: &[Passed],
    cells: &[Cell],
    volumes: &[Placed],
    report: &mut GasReport,
) {
    let mut jets = Vec::new();
    for (link, flow) in links.iter().zip(passed) {
        report.flows.push(LinkFlow {
            id: link.id,
            mass_flow: flow.jet.mass_flow,
            speed: flow.jet.speed,
            sonic: flow.jet.sonic,
            mixing: flow.mixing,
        });
        let target = &cells[link.opening.ends.1];
        if flow.jet.mass_flow <= 0.0 || flow.jet.thrust < FAINT_JET {
            continue;
        }
        let axis = (link.t.quat() * Vec3::Z).normalize_or(Vec3::Z);
        if let Some(from) = link.from.map(|i| &volumes[i])
            && is_dynamic(world, from.entity)
        {
            let force = -axis * flow.jet.thrust as f32;
            let arm = (link.t.position() - from.t.position()).as_vec3();
            add_force(world, from.entity, force, arm.cross(force), true);
        }
        if target.liquid {
            continue;
        }
        if let Some((hz, level)) =
            jet_noise(flow.jet.mass_flow, flow.jet.thrust, link.opening.diameter)
            && let Some(mut sounds) = world.get_resource_mut::<WorldSounds>()
        {
            sounds.blow(WorldRub::jet(link.id.0, link.t.translation, hz, level));
        }
        let (radius, speed) = as_fan(&flow.jet, target.density());
        if speed < 1.0 || radius <= 0.0 {
            continue;
        }
        jets.push(link.entity);
        let known = world.get::<WindSource>(link.entity).copied();
        let close = |a: f32, b: f32| (a - b).abs() <= 0.03 * b.abs();
        if known.is_some_and(|w| close(w.radius, radius) && close(w.speed, speed)) {
            continue;
        }
        if let Ok(mut e) = world.get_entity_mut(link.entity) {
            e.insert(WindSource {
                radius,
                speed,
                ..WindSource::new(WindSourceKind::Fan)
            });
        }
    }
    for old in std::mem::replace(&mut cache.jets, jets) {
        if !cache.jets.contains(&old)
            && let Ok(mut e) = world.get_entity_mut(old)
        {
            e.remove::<WindSource>();
        }
    }
}

/// Glissière d'un vérin.
fn slide(world: &World, entity: Entity) -> Option<(usize, f32)> {
    let rank = world
        .get::<Joints3d>(entity)?
        .links
        .iter()
        .position(|j| j.kind == JointKind::Slider)?;
    let at = world
        .get_resource::<Physics3d>()
        .and_then(|p| p.joint_states(entity).get(rank).map(|s| s.position));
    Some((rank, at.unwrap_or(0.0)))
}

/// Volume ajouté à chaque chambre par la sortie de ses tiges.
fn read_pistons(
    world: &mut World,
    index: &BTreeMap<EntityId, usize>,
    report: &mut GasReport,
) -> BTreeMap<usize, f64> {
    let mut query = world.query::<(Entity, Option<&EntityId>, &GasPiston)>();
    let pistons: Vec<(Entity, Option<EntityId>, GasPiston)> = query
        .iter(world)
        .map(|(e, id, p)| (e, id.copied(), *p))
        .collect();
    let mut out = BTreeMap::new();
    for (entity, id, piston) in pistons {
        let name = id.map_or_else(|| "sans ID".to_owned(), |i| i.to_string());
        let Some((_, at)) = slide(world, entity) else {
            report.problems.push(format!(
                "vérin {name} : il lui faut une articulation « slider » (Joints3d) ; gas_piston la crée"
            ));
            continue;
        };
        let Some(chamber) = piston.chamber else {
            continue;
        };
        if let Some(i) = index.get(&chamber) {
            let out_by = f64::from(at.clamp(0.0, piston.stroke.max(0.0)));
            *out.entry(*i).or_insert(0.0) += out_by * piston.area(true);
        } else {
            report
                .problems
                .push(format!("vérin {name} : la chambre {chamber} n'existe pas"));
        }
    }
    out
}

/// Règle le moteur de chaque glissière d'après la pression du moment.
fn drive_pistons(world: &mut World, index: &BTreeMap<EntityId, usize>, cells: &[Cell]) {
    let mut query = world.query::<(Entity, &GasPiston, &Transform3d)>();
    let pistons: Vec<(Entity, GasPiston, Vec3)> = query
        .iter(world)
        .map(|(e, p, t)| (e, *p, t.translation))
        .collect();
    for (entity, piston, position) in pistons {
        let Some((rank, at)) = slide(world, entity) else {
            continue;
        };
        let chamber = piston
            .chamber
            .and_then(|id| index.get(&id))
            .map(|i| &cells[*i]);
        let (motor, force) = match chamber {
            Some(cell) => {
                let gap = cell.pressure() - open_air(world, position).pressure;
                let area = piston.area(true);
                let force = (gap * area) as f32;
                // Le gaz se comporte comme un ressort autour de la position actuelle : la
                // physique le résout avec les masses, sans rebond numérique.
                let gamma = cell.mix.gamma(cell.kelvin);
                let stiffness =
                    (gamma * cell.pressure() * area * area / cell.volume).max(1.0) as f32;
                let motor = JointMotor {
                    position: Some(at + force / stiffness),
                    stiffness: Some(stiffness),
                    max_force: Some((2.0 * force.abs()).max(1.0)),
                    speed: None,
                };
                (Some(motor), force)
            }
            None => constant_drive(&piston),
        };
        if let Some(mut joints) = world.get_mut::<Joints3d>(entity)
            && let Some(link) = joints.links.get(rank)
            && !same_motor(link.motor, motor)
        {
            joints.links[rank].motor = motor;
        }
        if let Some(mut slot) = world.get_mut::<GasPiston>(entity)
            && (slot.force - force).abs() > 1e-3 * force.abs()
        {
            slot.force = force;
        }
    }
}

/// Air d'un réseau ou huile d'une pompe : une force, et une vitesse à ne pas dépasser.
fn constant_drive(piston: &GasPiston) -> (Option<JointMotor>, f32) {
    let drive = piston.drive.clamp(-1.0, 1.0);
    let area = piston.area(drive >= 0.0).max(0.0) as f32;
    let force = piston.pressure.max(0.0) * area;
    let motor = |speed: f32, force: f32| {
        Some(JointMotor {
            speed: Some(speed),
            max_force: Some(force),
            ..JointMotor::default()
        })
    };
    if force <= 0.0 {
        return (None, 0.0);
    }
    match piston.flow {
        // L'huile ne se comprime pas : la commande règle la vitesse, et la tige reste bloquée
        // à l'arrêt.
        Some(flow) => (
            motor(drive * flow.max(0.0) / area, force),
            force * drive.signum(),
        ),
        None if drive == 0.0 => (None, 0.0),
        None => (
            motor(AIR_SPEED * drive.signum(), force * drive.abs()),
            force * drive,
        ),
    }
}

fn same_motor(a: Option<JointMotor>, b: Option<JointMotor>) -> bool {
    let close = |a: Option<f32>, b: Option<f32>, step: f32| match (a, b) {
        (Some(a), Some(b)) => (a - b).abs() <= step.max(1e-4 * b.abs()),
        (None, None) => true,
        _ => false,
    };
    match (a, b) {
        (Some(a), Some(b)) => {
            close(a.position, b.position, 1e-6)
                && close(a.speed, b.speed, 1e-6)
                && close(a.stiffness, b.stiffness, 1e-3)
                && close(a.max_force, b.max_force, 1e-3)
        }
        (None, None) => true,
        _ => false,
    }
}

fn show_fireball(world: &mut World, cache: &mut Cache, entity: Entity, fire: SmokeFire) {
    world.entity_mut(entity).insert(fire);
    cache.fireballs.push((entity, fire, FIREBALL_SECONDS));
}

/// Retire les boules de feu finies : un joueur qui arrive plus tard ne revoit pas l'explosion.
fn fade_fireballs(world: &mut World, cache: &mut Cache, dt: f32) {
    cache.fireballs.retain_mut(|(entity, fire, left)| {
        *left -= dt;
        // Un feu réglé autrement depuis appartient à quelqu'un d'autre ; éteint, il reste à nous :
        // le serveur éteint les explosions finies au même moment.
        let ours = world.get::<SmokeFire>(*entity).is_some_and(|now| {
            *fire
                == SmokeFire {
                    enabled: fire.enabled,
                    ..*now
                }
        });
        if ours && *left <= 0.0 {
            if cache.vanishing.contains(entity) {
                world.despawn(*entity);
            } else {
                world.entity_mut(*entity).remove::<SmokeFire>();
            }
        }
        ours && *left > 0.0
    });
    let burning = &cache.fireballs;
    cache
        .vanishing
        .retain(|e| burning.iter().any(|(entity, ..)| entity == e));
}

fn light_charges(world: &mut World, cache: &mut Cache, report: &mut GasReport) {
    let mut query = world.query::<(Entity, &EntityId, &GasBlast, &Transform3d)>();
    let mut charges: Vec<(EntityId, Entity, GasBlast, Vec3)> = query
        .iter(world)
        .map(|(e, id, b, t)| (*id, e, *b, t.translation))
        .collect();
    charges.sort_by_key(|c| c.0);
    for (id, entity, GasBlast { tnt, vanish }, center) in charges {
        world.entity_mut(entity).remove::<GasBlast>();
        if !(tnt.is_finite() && tnt > 0.0 && center.is_finite()) {
            report.problems.push(format!(
                "charge {id} : « tnt » doit être positif, reçu {tnt}"
            ));
            continue;
        }
        if world.get::<SmokeFire>(entity).is_none() {
            // Boule de feu de même énergie, brûlée comme un carburant (45 MJ/kg).
            let fire = SmokeFire::explosion((f64::from(tnt) * TNT / 45e6) as f32);
            show_fireball(world, cache, entity, fire);
            if vanish {
                cache.vanishing.push(entity);
            }
        }
        start_wave(
            world,
            cache,
            report,
            (id, "explosion", center),
            (f64::from(tnt) * TNT, 0.0, 0.0),
        );
    }
}

fn start_wave(
    world: &mut World,
    cache: &mut Cache,
    report: &mut GasReport,
    (id, kind, center): (EntityId, &'static str, Vec3),
    (energy, pressure, inner): (f64, f64, f32),
) {
    let near = shock(energy, 1.0).pressure;
    if let Some(mut noises) = world.get_resource_mut::<Noises>()
        && near > 0.0
    {
        noises.push(Noise {
            position: center,
            loudness: (20.0 * (near / 20e-6).log10()) as f32,
            kind: "explosion".to_owned(),
            source: Some(id),
            flat: false,
        });
    }
    if let Some(mut sounds) = world.get_resource_mut::<WorldSounds>() {
        sounds.explode(Explosion {
            position: center,
            energy: energy as f32,
            source: Some(id),
        });
    }
    if let Some(mut signals) = world.get_resource_mut::<Signals>() {
        signals.push(Signal::Burst {
            entity: id,
            kind: kind.to_owned(),
            position: center.into(),
            energy: energy as f32,
        });
    }
    report.blasts.push(BlastReport {
        id,
        kind,
        position: center.into(),
        energy,
        pressure,
        hits: Vec::new(),
    });
    if kind != "implosion" {
        // Un bâtiment (phase 160) reçoit l'onde sur chacun de ses éléments, dans son équilibre.
        if let Some(mut buildings) = world.get_resource_mut::<Structures>() {
            buildings.explode(center, energy / TNT);
        }
        cache.waves.push(Wave {
            id,
            center,
            energy,
            inner,
            front: 0.0,
            report: report.blasts.len() - 1,
        });
    }
}

/// Fait avancer les ondes ; chaque objet est poussé une fois, quand le front l'atteint.
fn push_waves(world: &mut World, cache: &mut Cache, dt: f32, report: &mut GasReport) {
    if cache.waves.is_empty() {
        return;
    }
    let mut query = world.query_filtered::<(
        &EntityId,
        Entity,
        Option<&RigidBody3d>,
        &Collider3d,
        &Transform3d,
    ), Without<AttachedTo>>();
    let mut bodies: Vec<_> = query
        .iter(world)
        .filter(|(_, _, _, c, t)| !c.sensor && t.translation.is_finite())
        .map(|(id, e, b, c, t)| {
            let center = t.position() + (t.quat() * (c.offset * t.scale)).as_dvec3();
            let foil = Airfoil::new(&c.shape, t.scale);
            (
                *id,
                e,
                b.is_some_and(|b| b.kind == BodyKind::Dynamic),
                (foil, t.quat()),
                center,
            )
        })
        .collect();
    bodies.sort_by_key(|b| b.0);
    let Some(mut physics) = world.remove_resource::<Physics3d>() else {
        cache.waves.clear();
        return;
    };
    let mut ruins = world.remove_resource::<Ruins>();
    cache.waves.retain_mut(|wave| {
        let before = if wave.front == 0.0 { -1.0 } else { wave.front };
        wave.front += FRONT_SPEED as f32 * dt;
        for (id, entity, dynamic, (foil, turn), center) in &bodies {
            let away = (*center - wave.center.as_dvec3()).as_vec3();
            // Dans le volume éclaté, la distance n'est jamais nulle.
            let distance = away.length();
            if distance <= before || distance > wave.front || *id == wave.id {
                continue;
            }
            let reach = f64::from(distance.max(wave.inner * 0.5).max(0.1));
            let mut hit = shock(wave.energy, reach);
            let sheltered = physics
                .cast_ray(
                    &RayQuery3d {
                        origin: wave.center,
                        dir: away,
                        max_distance: (distance - 0.05).max(0.0),
                    },
                    &QueryFilter3d::fixed().excluding(*entity),
                )
                .is_some();
            if sheltered {
                hit = hit.sheltered();
            }
            if hit.pressure < FAINT_SHOCK {
                continue;
            }
            let mut speed = 0.0;
            if *dynamic && let Some(mass) = physics.mass_of(*entity) {
                let wind = away.normalize_or(Vec3::Y);
                let area = f64::from(foil.push(*turn, wind, 100.0).force.length()) / (0.5 * 1.204);
                let size = f64::from(foil.volume()).cbrt() / 2.0;
                speed = (hit.push(area, size) / f64::from(mass)).min(FASTEST) as f32;
                let push = away.normalize_or(Vec3::Y) * speed * mass;
                physics.apply_impulse(*entity, push, *center);
            }
            if let Some(ruins) = &mut ruins
                && !bearing(world, *entity)
            {
                ruins.blow(
                    *entity,
                    None,
                    Blow {
                        point: center.as_vec3(),
                        direction: away.normalize_or(Vec3::Y),
                        pressure: hit.pressure as f32,
                        reflected: hit.reflected() as f32,
                        duration: (hit.impulse / hit.pressure) as f32,
                    },
                );
            }
            // Un véhicule est cinématique, mais sa tôle et ses vitres sentent le souffle.
            let target = world.entity(*entity);
            if !*dynamic && !target.contains::<Breakable>() && !target.contains::<KinematicMass>() {
                continue;
            }
            if let Some(blast) = report.blasts.get_mut(wave.report) {
                blast.hits.push(BlastHit {
                    id: *id,
                    distance,
                    pressure: hit.pressure as f32,
                    speed,
                    sheltered,
                });
            }
        }
        shock(wave.energy, f64::from(wave.front)).pressure > FAINT_SHOCK
    });
    world.insert_resource(physics);
    if let Some(ruins) = ruins {
        world.insert_resource(ruins);
    }
}
