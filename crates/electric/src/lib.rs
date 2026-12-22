//! Phase 155 : électricité, décidée au serveur et calculée seulement là où quelque chose change.
//!
//! - Les appareils (`Electric`) et les câbles (`Cable`) forment des circuits ([`circuit`]) résolus
//!   par les lois d'Ohm et de Kirchhoff ([`solver`]).
//! - Un câble chauffe selon le courant, sa section et son métal : sa gaine fond, ses fils se
//!   touchent, le fusible saute ; sans fusible, il met le feu à ce qui l'entoure (`se_heat`).
//! - Le courant passe aussi dans l'eau, dans les objets métalliques et dans les gens ([`shock`]).
//! - Aimants et électroaimants tirent le fer et l'acier ([`magnet`]) ; la foudre tombe sur ce
//!   qui dépasse ([`storm`]).
//!
//! Le résultat visible est le composant `Power`, le seul calcul envoyé aux clients.

mod authoring;
pub mod circuit;
pub mod laws;
pub mod magnet;
pub mod shock;
pub mod solver;
pub mod storm;
mod surround;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use bevy_ecs::entity::Entity;
use bevy_ecs::query::{Changed, Or, QueryState, With};
use bevy_ecs::resource::Resource;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::world::World;
use glam::Vec3;
use se_command::{EntityId, MatterLibrary, Signal, Signals};
use se_core::{Engine, FixedStep};
use se_ecs::{
    Bolt, Cable, Device, Electric, ElectricState, HeatSource, Magnet, Power, RealMaterial, Shock,
    Transform3d,
};
use se_matter::{Conductor, Library};
use se_physics::{ExternalForce3d, Joints3d};

pub use authoring::{
    CableRequest, DeviceRequest, KINDS, MagnetRequest, Plan, StrikeRequest, cable_command,
    describe_circuit, device_command, magnet_command, strike_command, title,
};
pub use circuit::Circuit;
use circuit::{Event, NewWire, Unit};
pub use storm::fall_from_the_sky;

/// Ce qui entoure les circuits (eau, gens, objets) est relu tous les ce nombre de pas.
const LOOK: u64 = 4;
/// L'état exact est écrit dans l'ECS tous les ce nombre de pas.
const SAVE: u64 = 20;

/// Ce que le calcul a rencontré, relu par l'éditeur et les outils.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct ElectricReport {
    /// Appareils reliés ou non.
    pub devices: usize,
    /// Câbles.
    pub cables: usize,
    /// Circuits où quelque chose évolue encore.
    pub active: usize,
    /// Ce qui n'a pas pu être calculé, une phrase par problème.
    pub problems: BTreeSet<String>,
    /// Dernier coup de foudre.
    pub strike: Option<storm::Strike>,
}

/// Ce qui se recalcule sans rien perdre : l'état du jeu reste dans les composants.
#[derive(Resource, Default)]
struct Cache {
    circuit: Circuit,
    /// Nombre d'appareils et de câbles vus à la construction.
    counts: (usize, usize),
    built: bool,
    /// Rang de chaque appareil et de chaque câble.
    units: HashMap<Entity, usize>,
    wires: HashMap<Entity, usize>,
    library: Option<Library>,
    metals: HashMap<String, Result<Arc<Conductor>, String>>,
    problems: BTreeSet<String>,
    surround: surround::Surround,
    moved: Vec<usize>,
    /// Cordons qui peuvent casser, par objet où ils sont branchés.
    cords: HashMap<Entity, Vec<usize>>,
    /// Cordons à mesurer au prochain pas.
    tense: BTreeSet<usize>,
    unsaved: HashSet<usize>,
    /// Compteur de pas : seulement un rythme, jamais une donnée du jeu.
    tick: u64,
}

impl Cache {
    fn refresh(&mut self, world: &World) {
        let changed = world
            .get_resource_ref::<MatterLibrary>()
            .is_some_and(|l| bevy_ecs::change_detection::DetectChanges::is_changed(&l));
        if self.library.is_none() || changed {
            self.metals.clear();
            self.library = MatterLibrary::of(world).ok();
        }
    }

    fn metal(&mut self, name: &str) -> Result<Arc<Conductor>, String> {
        if let Some(known) = self.metals.get(name) {
            return known.clone();
        }
        let found = self
            .library
            .as_ref()
            .ok_or_else(|| "bibliothèque de matériaux illisible".to_owned())
            .and_then(|l| l.conductor(name).map_err(|e| e.to_string()))
            .map(Arc::new);
        self.metals.insert(name.to_owned(), found.clone());
        found
    }
}

/// Installe l'électricité. À appeler juste après `se_heat::install_heat`, avant la physique.
pub fn install_electricity(engine: &mut Engine) {
    engine.world.insert_resource(Cache::default());
    engine.world.insert_resource(ElectricReport::default());
    engine.add_fixed_systems((storm::fall_from_the_sky, electric_step).chain());
}

/// Composants calculés au serveur que les clients reçoivent.
pub const REPLICATED: &[&str] = &["Electric", "Cable", "Power", "Magnet", "Shock", "Bolt"];

type AnyElectric = Or<(
    With<Electric>,
    With<Cable>,
    With<Magnet>,
    With<Shock>,
    With<Bolt>,
    With<Power>,
)>;
type Touched = Or<(Changed<Electric>, Changed<Cable>)>;
/// Ce qui porte un bout de câble et vient de bouger.
type Displaced = (
    Changed<Transform3d>,
    Or<(With<Electric>, With<RealMaterial>)>,
);

/// Système exclusif : un pas de tous les circuits. Un monde sans électricité ne coûte rien.
pub fn electric_step(
    world: &mut World,
    any: &mut QueryState<(), AnyElectric>,
    touched: &mut QueryState<Entity, Touched>,
    devices: &mut QueryState<(), With<Electric>>,
    cables: &mut QueryState<(), With<Cable>>,
    displaced: &mut QueryState<Entity, Displaced>,
) {
    if any.query(world).is_empty() {
        if world
            .get_resource::<Cache>()
            .is_some_and(|c| c.built || !c.problems.is_empty())
        {
            world.insert_resource(Cache::default());
            // Le dernier coup de foudre reste lisible une fois l'éclair effacé.
            let strike = world
                .remove_resource::<ElectricReport>()
                .and_then(|r| r.strike);
            world.insert_resource(ElectricReport {
                strike,
                ..ElectricReport::default()
            });
        }
        return;
    }
    let dt = f64::from(world.get_resource::<FixedStep>().map_or(0.05, |s| s.0));
    let mut cache = world.remove_resource::<Cache>().unwrap_or_default();
    cache.refresh(world);

    let counts = (devices.iter(world).len(), cables.iter(world).len());
    let changed: Vec<Entity> = touched.iter(world).collect();
    if !cache.built || counts != cache.counts || !follow(world, &mut cache, &changed) {
        save(world, &mut cache);
        rebuild(world, &mut cache);
        cache.counts = counts;
    }
    if cache.tick.is_multiple_of(LOOK) {
        surround::look(world, &mut cache);
    }
    if !cache.cords.is_empty() {
        for entity in displaced.iter(world) {
            if let Some(cords) = cache.cords.get(&entity) {
                cache.tense.extend(cords);
            }
        }
        tighten(world, &mut cache);
    }
    cache.moved.clear();
    let mut moved = std::mem::take(&mut cache.moved);
    let events = cache.circuit.step(dt, &mut moved);
    cache.moved = moved;
    for event in events {
        if let Event::Burning(wire) = event {
            surround::ignite(world, &cache, wire);
        }
    }
    publish(world, &mut cache);
    if cache.tick.is_multiple_of(SAVE) {
        save(world, &mut cache);
    }
    surround::shock(world, &mut cache, dt);
    attract(world, &cache);
    world.insert_resource(cache);
    storm::step(world, dt);
    let mut cache = world.remove_resource::<Cache>().unwrap_or_default();

    let report = ElectricReport {
        devices: counts.0,
        cables: counts.1,
        active: cache.circuit.active(),
        problems: cache.problems.clone(),
        strike: world
            .get_resource::<ElectricReport>()
            .and_then(|r| r.strike.clone()),
    };
    if world.get_resource::<ElectricReport>() != Some(&report) {
        world.insert_resource(report);
    }
    cache.tick += 1;
    world.insert_resource(cache);
}

/// Reprend les réglages modifiés sans refaire les circuits. `false` : leur forme a changé.
fn follow(world: &World, cache: &mut Cache, changed: &[Entity]) -> bool {
    // D'abord les câbles remis à neuf : ils repartent froids et sans usure, même si la suite
    // refait tous les circuits.
    for entity in changed {
        if let Some(cable) = world.get::<Cable>(*entity)
            && let Some(&index) = cache.wires.get(entity)
        {
            let wire = &mut cache.circuit.wires[index];
            let old = &wire.cable;
            if cable.broken < old.broken
                || (cable.insulated && !old.insulated)
                || (!cable.cut && old.cut)
            {
                wire.state = ElectricState::default();
                cache.unsaved.insert(cache.circuit.island_of(index));
            }
        }
    }
    for &entity in changed {
        if let Some(electric) = world.get::<Electric>(entity) {
            let Some(&index) = cache.units.get(&entity) else {
                return false;
            };
            let unit = &mut cache.circuit.units[index];
            let Some(old) = unit.electric else {
                return false;
            };
            if old != *electric {
                if std::mem::discriminant(&old.device) != std::mem::discriminant(&electric.device) {
                    return false;
                }
                if let (Device::Battery { charge: a, .. }, Device::Battery { charge: b, .. }) =
                    (old.device, electric.device)
                    && a != b
                {
                    unit.state.charge = f64::from(b);
                }
                unit.electric = Some(*electric);
                // Remplacé ou réarmé : il repart froid.
                if !electric.burnt {
                    unit.fault = None;
                    unit.state.trip = 0.0;
                    if old.burnt {
                        unit.state.heat = 0.0;
                    }
                }
                cache.circuit.wake_unit(index);
            }
        }
        if let Some(cable) = world.get::<Cable>(entity) {
            let Some(&index) = cache.wires.get(&entity) else {
                return false;
            };
            let wire = &mut cache.circuit.wires[index];
            if wire.cable != *cable {
                let same_shape = Cable {
                    insulated: wire.cable.insulated,
                    cut: wire.cable.cut,
                    broken: wire.cable.broken,
                    ..cable.clone()
                } == wire.cable;
                if !same_shape {
                    return false;
                }
                if cable.insulated && !cable.cut {
                    wire.state.trip = 0.0;
                }
                wire.cable = cable.clone();
                cache.circuit.refit(index);
                cache.tense.insert(index);
            }
        }
    }
    true
}

/// Refait tous les circuits à partir des composants.
fn rebuild(world: &mut World, cache: &mut Cache) {
    cache.problems.clear();
    cache.built = true;
    let mut query = world.query::<(
        Entity,
        Option<&EntityId>,
        &Electric,
        Option<&ElectricState>,
        Option<&Transform3d>,
        Option<&Power>,
    )>();
    let mut units: Vec<Unit> = query
        .iter(world)
        .map(|(entity, id, electric, state, t, power)| {
            let mut state = state.copied().unwrap_or_default();
            if power.is_none()
                && let Device::Battery { charge, .. } = electric.device
            {
                state.charge = f64::from(charge);
            }
            let id = id.map_or(u64::MAX - u64::from(entity.index_u32()), |i| i.0);
            let at = t.map_or(Vec3::ZERO, |t| t.translation);
            let mut unit = Unit::new(entity, id, Some(*electric), state, at);
            unit.power = power.copied().unwrap_or_default();
            // Remplacé ou réarmé depuis la dernière mesure : la panne est oubliée.
            let stopped = electric.burnt
                || matches!(
                    electric.device,
                    Device::Breaker { closed: false, .. } | Device::Generator { on: false, .. }
                );
            unit.fault = unit.power.fault.filter(|_| stopped);
            unit
        })
        .collect();
    units.sort_by_key(|u| u.id);

    let mut query = world.query::<(Entity, Option<&EntityId>, &Cable, Option<&ElectricState>)>();
    let mut cables: Vec<(Entity, u64, Cable, ElectricState)> = query
        .iter(world)
        .map(|(e, id, c, s)| {
            let id = id.map_or(u64::MAX - u64::from(e.index_u32()), |i| i.0);
            (e, id, c.clone(), s.copied().unwrap_or_default())
        })
        .collect();
    cables.sort_by_key(|c| c.1);

    // Objets conducteurs reliés à un câble : clôture, rail, cuve en métal.
    let mut known: HashSet<u64> = units.iter().map(|u| u.id).collect();
    let mut places: HashMap<u64, Vec3> = units.iter().map(|u| (u.id, u.position)).collect();
    for (_, id, cable, _) in &cables {
        for plug in [cable.from, cable.to] {
            if known.contains(&plug.id) {
                continue;
            }
            let Ok(entity) = se_command::entity_by_id(world, EntityId(plug.id)) else {
                cache
                    .problems
                    .insert(format!("câble {id} : l'appareil {} n'existe pas", plug.id));
                continue;
            };
            let material = world
                .get::<RealMaterial>(entity)
                .map(|m| m.material.clone());
            let conducts = material
                .as_deref()
                .is_some_and(|m| cache.metal(m).is_ok_and(|c| c.conducts()));
            if !conducts {
                cache.problems.insert(format!(
                    "câble {id} : l'entité {} n'est ni un appareil électrique ni un objet en métal",
                    plug.id
                ));
                continue;
            }
            let at = world
                .get::<Transform3d>(entity)
                .map_or(Vec3::ZERO, |t| t.translation);
            known.insert(plug.id);
            places.insert(plug.id, at);
            units.push(Unit::new(
                entity,
                plug.id,
                None,
                ElectricState::default(),
                at,
            ));
        }
    }
    let mut wires = Vec::with_capacity(cables.len());
    for (entity, id, cable, state) in cables {
        let metal = match cache.metal(&cable.material) {
            Ok(metal) if metal.conducts() => metal,
            Ok(_) => {
                cache.problems.insert(format!(
                    "câble {id} : « {} » ne conduit pas ; essayez cuivre ou aluminium",
                    cable.material
                ));
                continue;
            }
            Err(e) => {
                cache.problems.insert(format!("câble {id} : {e}"));
                continue;
            }
        };
        let ends =
            [cable.from.id, cable.to.id].map(|i| places.get(&i).copied().unwrap_or_default());
        let length = cable
            .length
            .map_or_else(|| path_length(&cable, ends), f64::from)
            .max(0.05);
        if !(cable.section.is_finite() && cable.section > 0.0) {
            cache
                .problems
                .insert(format!("câble {id} : section positive attendue (mm²)"));
            continue;
        }
        wires.push(NewWire {
            entity,
            id,
            cable,
            metal,
            length,
            state,
        });
    }
    cache.circuit = Circuit::new(units, wires).0;
    for wire in &mut cache.circuit.wires {
        wire.power = world.get::<Power>(wire.entity).copied().unwrap_or_default();
    }
    cache.units = (cache.circuit.units.iter().enumerate())
        .filter(|(_, u)| u.electric.is_some())
        .map(|(i, u)| (u.entity, i))
        .collect();
    cache.wires = (cache.circuit.wires.iter().enumerate())
        .map(|(i, w)| (w.entity, i))
        .collect();
    cache.cords.clear();
    cache.tense.clear();
    for (i, wire) in cache.circuit.wires.iter().enumerate() {
        if wire.cable.strands > 0 && wire.cable.length.is_some() {
            cache.tense.insert(i);
            for unit in wire.units {
                let entity = cache.circuit.units[unit].entity;
                cache.cords.entry(entity).or_default().push(i);
            }
        }
    }
    // Un câble refusé n'est pas relié : le garder connu évite de tout refaire à chaque pas.
    cache.unsaved.clear();
    cache.surround = surround::Surround::default();
}

/// Tend les cordons dont un bout a bougé ; un brin au plus casse par pas dans chacun.
fn tighten(world: &World, cache: &mut Cache) {
    for w in std::mem::take(&mut cache.tense) {
        let wire = &cache.circuit.wires[w];
        let ends = (wire.units).map(|u| world.get::<Transform3d>(cache.circuit.units[u].entity));
        let [Some(from), Some(to)] = ends.map(|t| t.map(Transform3d::position)) else {
            continue;
        };
        let mut at = from;
        let mut distance = 0.0;
        for next in (wire.cable.path.iter())
            .map(|p| Vec3::from_array(*p).as_dvec3())
            .chain([to])
        {
            distance += at.distance(next);
            at = next;
        }
        if cache.circuit.pull(w, distance) {
            cache.tense.insert(w);
        }
        cache.unsaved.insert(cache.circuit.island_of(w));
    }
}

/// Longueur (m) du chemin d'un câble.
fn path_length(cable: &Cable, ends: [Vec3; 2]) -> f64 {
    let mut at = ends[0];
    let mut total = 0.0;
    for next in cable
        .path
        .iter()
        .map(|p| Vec3::from_array(*p))
        .chain([ends[1]])
    {
        total += f64::from(at.distance(next));
        at = next;
    }
    total
}

/// Écrit les mesures qui ont changé, prévient les scripts et transmet chaleur et rotation.
fn publish(world: &mut World, cache: &mut Cache) {
    let mut signals = Vec::new();
    let moved = std::mem::take(&mut cache.moved);
    for &island in &moved {
        cache.unsaved.insert(island);
        let (units, wires) = cache.circuit.fresh(island);
        for u in units {
            let power = cache.circuit.measure(u);
            let unit = &mut cache.circuit.units[u];
            if std::mem::take(&mut unit.touched)
                && let Some(electric) = unit.electric
                && let Some(mut place) = world.get_mut::<Electric>(unit.entity)
            {
                *place = electric;
            }
            let known = unit.power;
            if power == known && world.get::<Power>(unit.entity).is_some() {
                continue;
            }
            unit.power = power;
            let (entity, id, electric) = (unit.entity, unit.id, unit.electric);
            let first = write(world, entity, power);
            if let Some(electric) = electric {
                drive(world, entity, &electric.device, &power);
            }
            let on = power.level > 0.0;
            if !first && (on != (known.level > 0.0) || power.fault != known.fault) {
                signals.push(Signal::Power {
                    entity: EntityId(id),
                    on,
                    fault: power.fault,
                });
            }
        }
        for w in wires {
            let power = cache.circuit.measure_wire(w);
            let wire = &mut cache.circuit.wires[w];
            if std::mem::take(&mut wire.touched)
                && let Some(mut place) = world.get_mut::<Cable>(wire.entity)
            {
                place.insulated = wire.cable.insulated;
                place.cut = wire.cable.cut;
                place.broken = wire.cable.broken;
            }
            let known = wire.power;
            if power == known && world.get::<Power>(wire.entity).is_some() {
                continue;
            }
            wire.power = power;
            let (entity, id) = (wire.entity, wire.id);
            let first = write(world, entity, power);
            if !first && power.fault != known.fault {
                signals.push(Signal::Power {
                    entity: EntityId(id),
                    on: power.fault.is_none(),
                    fault: power.fault,
                });
            }
        }
    }
    cache.moved = moved;
    if !signals.is_empty() {
        let mut queue = world.get_resource_or_insert_with(Signals::default);
        for signal in signals {
            queue.push(signal);
        }
    }
}

/// Écrit une mesure ; `true` si l'entité n'en avait pas.
fn write(world: &mut World, entity: Entity, power: Power) -> bool {
    if let Some(mut place) = world.get_mut::<Power>(entity) {
        *place = power;
        return false;
    }
    if let Ok(mut entity) = world.get_entity_mut(entity) {
        entity.insert(power);
    }
    true
}

/// Un chauffage chauffe l'objet ou la cuve qui le porte ; un moteur entraîne sa charnière.
fn drive(world: &mut World, entity: Entity, device: &Device, power: &Power) {
    match *device {
        Device::Heater { .. } => {
            let watts = power.watts.max(0.0);
            let known = world.get::<HeatSource>(entity).map(|s| s.power);
            if watts <= 0.0 {
                if known.is_some() {
                    world.entity_mut(entity).remove::<HeatSource>();
                }
            } else if known.is_none_or(|k| (k - watts).abs() > 0.01 * watts) {
                let heats = world.get::<RealMaterial>(entity).is_some()
                    || world.get::<se_ecs::LiquidTank>(entity).is_some();
                if heats {
                    world.entity_mut(entity).insert(HeatSource {
                        power: watts,
                        ..HeatSource::default()
                    });
                }
            }
        }
        Device::Motor {
            volts,
            watts,
            rpm,
            load,
            blocked,
        } => {
            let law = laws::MotorLaw::new(volts, watts, rpm, load, blocked);
            let speed = (f64::from(power.level) * law.speed).to_degrees() as f32;
            let known = world
                .get::<Joints3d>(entity)
                .and_then(|j| j.links.iter().find_map(|l| l.motor.and_then(|m| m.speed)));
            if known.is_some_and(|k| (k - speed).abs() > 0.01 * k.abs().max(1.0))
                && let Some(mut joints) = world.get_mut::<Joints3d>(entity)
            {
                for motor in joints.links.iter_mut().filter_map(|l| l.motor.as_mut()) {
                    motor.speed = Some(speed);
                    motor.max_force = Some((law.torque * 2.0) as f32);
                }
            }
        }
        _ => {}
    }
}

/// Garde l'état exact dans l'ECS, pour les sauvegardes.
fn save(world: &mut World, cache: &mut Cache) {
    let mut islands: Vec<usize> = cache.unsaved.drain().collect();
    islands.sort_unstable();
    for island in islands {
        let (units, wires) = cache.circuit.members(island);
        let (units, wires) = (units.to_vec(), wires.to_vec());
        for u in units {
            let unit = &mut cache.circuit.units[u];
            if unit.electric.is_some() && unit.state != unit.saved {
                unit.saved = unit.state;
                store(world, unit.entity, unit.state);
            }
        }
        for w in wires {
            let wire = &mut cache.circuit.wires[w];
            if wire.state != wire.saved {
                wire.saved = wire.state;
                store(world, wire.entity, wire.state);
            }
        }
    }
}

fn store(world: &mut World, entity: Entity, state: ElectricState) {
    if let Ok(mut entity) = world.get_entity_mut(entity) {
        entity.insert(state);
    }
}

/// Aimants et électroaimants tirent les objets mobiles en fer et les autres aimants.
fn attract(world: &mut World, cache: &Cache) {
    let Some(library) = &cache.library else {
        return;
    };
    let pushes = surround::magnetism(world, &cache.circuit, library);
    for (entity, force) in pushes {
        let Ok(mut entity) = world.get_entity_mut(entity) else {
            continue;
        };
        if !entity.contains::<ExternalForce3d>() {
            entity.insert(ExternalForce3d::default());
        }
        if let Some(mut external) = entity.get_mut::<ExternalForce3d>() {
            external.force += force;
            external.settling = true;
        }
    }
}
