//! Systèmes à pas fixe : physique des véhicules sans conducteur réseau, bots, passagers.

use std::collections::HashMap;

use glam::Vec3;
use se_command::EntityId;
use se_core::{Engine, FixedStep, SessionHooks, SimLod};
use se_ecs::entity::Entity;
use se_ecs::query::{With, Without};
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, EcsError, Transform3d};
use se_net::{Bot, Everywhere, MoveInput, Player, Replicated};
use se_physics::{Physics3d, Physics3dConfig, Reaction, install_physics3d};

use crate::bots::{ai_input, look_after};
use crate::collide::vehicle_collisions;
use crate::components::{
    DriverLink, ScriptedMotion, Seated, Seats, Vehicle, VehicleAi, VehicleControls,
    register_vehicle_components,
};
use crate::controls::{BUTTON_AIDS, BUTTON_RIGHTING};
use crate::damage::step::{Crashes, damage_system};
use crate::damage::{Crash, CrashLog};
use crate::equipment::{VehicleEquipment, switch_aids};
use crate::ground::GroundResource;
use crate::hull::VehicleHull;
use crate::land::dig;
use crate::land::rail::RailTrack;
use crate::land::{Rigging, refresh, refresh_rails};
use crate::lights;
use crate::occupants::{eject_occupants, seat_bodies};
use crate::params::VehicleParams;
use crate::parked::{Parked, has_stopped};
use crate::physics::{rest, step_hull};
use crate::real::RealCarParams;
use crate::righting;
use crate::road::road_weather;
use crate::seats::{ensure_id, seat_transform};
use crate::solid::{Recoil, WorldGround, any, ensure_vehicle_bodies, hull_of, kept, recoil};
use crate::state::{FLAG_AIDS_OFF, VehicleState};

/// Sous-pas maximal (en ticks) d'un véhicule lointain qui rattrape son retard.
const MAX_LOD_SUBSTEP_TICKS: u32 = 4;

/// `true` si `driver` est un vrai joueur réseau : son véhicule avance par ses entrées
/// (crochet réseau), jamais par le système.
fn is_network_driver(world: &World, driver: Option<Entity>) -> bool {
    driver.is_some_and(|d| world.get::<Player>(d).is_some() && world.get::<Bot>(d).is_none())
}

/// Ticks sans commande d'un conducteur en ligne avant que son véhicule continue seul (0,5 s).
const SILENT_TICKS: u32 = 10;

/// Suit la connexion du conducteur en ligne de `vehicle`. `true` si elle s'est tue : le véhicule
/// avance alors sans commande, comme avec un pilote qui a tout lâché.
fn driver_went_silent(world: &mut World, vehicle: Entity) -> bool {
    let mut link = world
        .get::<DriverLink>(vehicle)
        .copied()
        .unwrap_or_default();
    link.silent = if link.stepped {
        0
    } else {
        link.silent.saturating_add(1)
    };
    link.stepped = false;
    let alone = link.silent > SILENT_TICKS;
    if alone {
        link.owed = link.owed.saturating_add(1);
    }
    world.entity_mut(vehicle).insert(link);
    alone
}

/// État d'un véhicule prêt pour son pas, une fois compté le choc rendu par les
/// objets poussés pendant le dernier pas de la physique.
fn ready(world: &mut World, entity: Entity) -> Option<VehicleState> {
    let vehicle = world.get::<Vehicle>(entity)?;
    let mass = vehicle.params.mass();
    let measured = (vehicle.params.real_car()).is_some_and(RealCarParams::has_measured_tyres);
    let (rolls, two_wheels) = match &vehicle.params {
        VehicleParams::RealCar(_) => (true, false),
        VehicleParams::Built(b) => (true, b.land.bike.is_some()),
        _ => (false, false),
    };
    let mut state = world
        .get::<VehicleState>(entity)
        .copied()
        .unwrap_or_default();
    let felt = world
        .get_resource::<Physics3d>()
        .is_some_and(|p| p.has_reaction(entity))
        .then(|| world.get_resource_mut::<Physics3d>())
        .flatten()
        .map(|mut p| p.take_reaction(entity))
        .unwrap_or_default();
    if !felt.is_empty() {
        let felt_by = recoil(state.velocity, &felt, mass);
        state.velocity += felt_by.change;
        let limit = state.ground_speed();
        state.speed = state.speed.clamp(-limit, limit);
        if let Some(crash) = crash_of(&state, &felt, &felt_by) {
            note(world, entity, vec![crash]);
        }
    }
    if rolls {
        // Dans l'état, donc envoyée au conducteur : il prédit avec la même route mouillée.
        let at = world
            .get::<Transform3d>(entity)
            .map_or(Vec3::ZERO, |t| t.translation);
        (state.car.wet, state.car.snow) = road_weather(world, at, state.car.wet);
        if measured {
            state.car.rubber.ambient = crate::road::air_temperature(world);
        }
        let own = world.get::<VehicleEquipment>(entity);
        state.car.asked = own.map_or(0, VehicleEquipment::asked);
        state.car.health = crate::mechanics::health_of(world, entity);
        if own.is_none_or(|e| e.aids) {
            state.flags &= !FLAG_AIDS_OFF;
        } else {
            state.flags |= FLAG_AIDS_OFF;
        }
        if two_wheels {
            state.land.road = [state.car.wet, state.car.snow];
        }
    }
    Some(state)
}

/// Part de l'énergie d'un choc contre un objet poussé que prend la tôle ; l'objet dissipe le reste.
const SHEET_SHARE: f32 = 0.5;
/// Demi-largeur (m) de carrosserie touchée par un objet poussé.
const DEBRIS_REACH: f32 = 0.4;

/// Ce que la tôle sent d'un mur qui cède ou d'un objet poussé.
fn crash_of(state: &VehicleState, felt: &Reaction, felt_by: &Recoil) -> Option<Crash> {
    let back = state.rotation().inverse();
    let at = back * (felt.point()? - state.exact()).as_vec3();
    let push = (back * felt_by.change).try_normalize()?;
    (felt_by.energy > 0.0).then(|| Crash {
        at,
        push,
        energy: felt_by.energy * SHEET_SHARE,
        jolt: felt_by.change.length(),
        reach: (-DEBRIS_REACH, DEBRIS_REACH),
        ..Crash::default()
    })
}

/// Écrit l'état d'un véhicule après son pas : `VehicleState` et `Transform3d`.
pub(crate) fn settle(world: &mut World, entity: Entity, state: VehicleState) {
    let arm = world.get::<Vehicle>(entity).and_then(|v| match &v.params {
        VehicleParams::Built(b) if b.land.arm.is_some() => Some(b.clone()),
        _ => None,
    });
    if let Some(arm) = arm.as_ref().and_then(|b| b.land.arm.as_ref()) {
        let was = world
            .get::<VehicleState>(entity)
            .map_or(state.land.arm.soil, |s| s.land.arm.soil);
        let now = dig::Pose {
            at: state.position,
            rotation: state.rotation(),
            arm: &state.land.arm,
        };
        dig::note(world, arm, was, now);
    }
    let mut e = world.entity_mut(entity);
    let base = e.get::<Transform3d>().copied();
    let pose = state.transform(&base.unwrap_or_default());
    // Réécrits sur place : `insert` retrouverait d'abord où ranger l'entité.
    match e.get_mut::<VehicleState>() {
        Some(mut old) => *old = state,
        None => {
            e.insert(state);
        }
    }
    if base.is_some_and(|base| looks_same(&base, &pose)) {
        return;
    }
    match e.get_mut::<Transform3d>() {
        Some(mut old) => *old = pose,
        None => {
            e.insert(pose);
        }
    }
}

/// La même place, tournée pareil à l'œil : à l'arrêt, les ressorts d'une voiture tremblent encore d'un milliardième
/// de degré, et chaque écriture renverrait sa pose exacte à tous les joueurs. L'écart se mesure à
/// la pose écrite : il ne s'accumule pas.
fn looks_same(old: &Transform3d, new: &Transform3d) -> bool {
    old.position() == new.position()
        && (old.rotation - new.rotation).abs().max_element() < 1e-3
        && old.scale == new.scale
}

/// Avance un véhicule d'un pas : écrit `VehicleState` et `Transform3d`.
pub fn apply_step(world: &mut World, entity: Entity, input: MoveInput, dt: f32) {
    let Some(vehicle) = world.get::<Vehicle>(entity).cloned() else {
        return;
    };
    let Some(state) = ready(world, entity) else {
        return;
    };
    switch_aids(world, entity, &vehicle.params, (input, state.last_buttons));
    let log = CrashLog::default();
    let ground = WorldGround::around(world, Some(entity), state.exact())
        .for_step(&state, vehicle.params.length(), dt)
        .noting(&log);
    let hull = hull_of(world, entity, &vehicle.params);
    let next = step_hull(&vehicle.params, &hull, &state, input, &ground, dt);
    settle(world, entity, next);
    righting::update(world, entity, &vehicle.params, input, dt);
    lights::update(world, entity, input, true);
    crate::horn::press(world, entity, input.horn);
    crate::mechanics::tell(world, entity);
    note(world, entity, log.into_inner());
}

/// Garde les chocs d'un pas pour la casse, à la fin du tick.
fn note(world: &mut World, entity: Entity, crashes: Vec<Crash>) {
    if !crashes.is_empty() {
        world
            .get_resource_or_insert_with(Crashes::default)
            .0
            .extend(crashes.into_iter().map(|c| (entity, c)));
    }
}

/// Pas d'un véhicule sans conducteur réseau, calculé sans rien écrire dans le monde.
struct Job {
    entity: Entity,
    state: VehicleState,
    /// Boutons tenus au pas précédent.
    held: u8,
    ai: Option<VehicleAi>,
    input: MoveInput,
    /// Conduit par un joueur, un bot ou des commandes tenues.
    running: bool,
    /// Sans conducteur, il n'a pas bougé pendant ce pas.
    still: bool,
    substeps: u32,
    dt: f32,
    crashes: Vec<Crash>,
}

/// Mémoire des pas, gardée d'un tick à l'autre.
#[derive(se_ecs::resource::Resource, Default)]
struct Jobs(Vec<Job>);

impl Job {
    fn run(&mut self, world: &World) {
        let Some(vehicle) = world.get::<Vehicle>(self.entity) else {
            return;
        };
        let params = &vehicle.params;
        let boxed;
        let hull = match world.get::<VehicleHull>(self.entity) {
            Some(hull) => hull,
            None => {
                boxed = VehicleHull::of_params(params);
                &boxed
            }
        };
        let before = self.state;
        if let Some(ai) = &mut self.ai {
            let ground = WorldGround::around(world, Some(self.entity), self.state.exact());
            look_after(ai, params, &mut self.state, &ground);
            self.input = ai_input(ai, params, &self.state, &ground);
        }
        let log = CrashLog::default();
        for _ in 0..self.substeps {
            let ground = WorldGround::around(world, Some(self.entity), self.state.exact())
                .for_step(&self.state, params.length(), self.dt)
                .noting(&log);
            self.state = step_hull(params, hull, &self.state, self.input, &ground, self.dt);
        }
        self.crashes = log.into_inner();
        self.still = !self.running && self.crashes.is_empty() && has_stopped(&before, &self.state);
    }
}

/// Boutons du conducteur : aides coupées, voiture retournée remise sur ses roues, feux.
fn press_buttons(world: &mut World, job: &Job) {
    let rare = BUTTON_AIDS | BUTTON_RIGHTING;
    if (job.input.buttons & rare != 0 || righting::is_held(world, job.entity))
        && let Some(vehicle) = world.get::<Vehicle>(job.entity).cloned()
    {
        let (entity, params) = (job.entity, &vehicle.params);
        switch_aids(world, entity, params, (job.input, job.held));
        let dt = job.dt * job.substeps as f32;
        righting::update(world, entity, params, job.input, dt);
    }
    lights::update(world, job.entity, job.input, job.running);
    crate::horn::press(world, job.entity, job.input.horn);
    crate::mechanics::tell(world, job.entity);
}

/// Occupants assis, par identifiant.
fn seated_now(world: &mut World) -> HashMap<EntityId, (Entity, Seated)> {
    if !any::<Seated>(world) {
        return HashMap::new();
    }
    world
        .query::<(Entity, &EntityId, &Seated)>()
        .iter(world)
        .map(|(e, id, s)| (*id, (e, *s)))
        .collect()
}

/// Remet les places de `entity` à la taille juste, sans les occupants qui n'y sont plus assis.
/// Renvoie son conducteur.
fn tidy_seats(
    world: &mut World,
    (id, entity): (EntityId, Entity),
    places: usize,
    seated: &HashMap<EntityId, (Entity, Seated)>,
) -> Option<Entity> {
    let old = world.get::<Seats>(entity);
    if old.is_some_and(|s| s.occupants.len() == places && s.count() == 0) {
        return None;
    }
    let mut seats = old.cloned().unwrap_or_default();
    seats.occupants.resize(places, None);
    for (index, slot) in seats.occupants.iter_mut().enumerate() {
        let here = |o: &EntityId| {
            seated
                .get(o)
                .is_some_and(|(_, s)| s.vehicle == id && usize::from(s.seat) == index)
        };
        *slot = slot.filter(here);
    }
    let driver = seats.driver().and_then(|d| seated.get(&d).map(|(e, _)| *e));
    let changed = old != Some(&seats);
    if changed {
        world.entity_mut(entity).insert(seats);
    }
    driver
}

/// Système exclusif : chaque véhicule sans conducteur réseau avance d'un pas (bot, entrée
/// locale `VehicleControls` ou entrée neutre), dans l'ordre des `EntityId` (déterministe),
/// puis les passagers sont posés à leur place. Les pas se calculent sur plusieurs fils. Les places d'occupants disparus sont libérées.
pub fn vehicle_step_system(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    refresh_rails(world);
    ensure_vehicle_bodies(world);
    crate::puddles::puddle_system(world);
    let seated = seated_now(world);
    let found: Vec<(Option<EntityId>, Entity)> =
        kept::<(Entity, Option<&EntityId>), With<Vehicle>, _>(world, |query, world| {
            query.iter(world).map(|(e, id)| (id.copied(), e)).collect()
        });
    // Véhicules sans identifiant (bots créés par le serveur) : on leur en donne un.
    let mut vehicles: Vec<(EntityId, Entity)> = found
        .into_iter()
        .map(|(id, e)| (id.unwrap_or_else(|| ensure_id(world, e)), e))
        .collect();
    vehicles.sort_unstable_by_key(|(id, _)| *id);
    let mut jobs = std::mem::take(&mut world.get_resource_or_insert_with(Jobs::default).0);
    let mut parked = std::mem::take(&mut *world.get_resource_or_insert_with(Parked::default));
    parked.forget_lost(world);
    parked.look_down(world);
    for (id, entity) in vehicles {
        let Some(places) = world.get::<Vehicle>(entity).map(Vehicle::seat_count) else {
            continue;
        };
        let driver = tidy_seats(world, (id, entity), places, &seated);
        if world.get::<ScriptedMotion>(entity).is_some() {
            continue;
        }
        let online = is_network_driver(world, driver);
        if online {
            if !driver_went_silent(world, entity) {
                continue;
            }
        } else if world.get::<DriverLink>(entity).is_some() {
            world.entity_mut(entity).remove::<DriverLink>();
        }
        // LOD de simulation (phase 99) : un véhicule lointain avance moins souvent, du temps
        // écoulé, en sous-pas d'au plus 4 ticks (stabilité de la physique simplifiée).
        let ticks = se_core::sim_ticks(world.get::<SimLod>(entity));
        if ticks == 0 {
            continue;
        }
        let running = online
            || world.get::<VehicleAi>(entity).is_some()
            || world.get::<VehicleControls>(entity).is_some()
            // Descendu sans relâcher : encore un pas pour couper l'avertisseur.
            || world.get::<crate::horn::HornPress>(entity).is_some()
            || world
                .get::<crate::VehicleMechanics>(entity)
                .is_some_and(|m| m.bench);
        if !running && parked.sleeps(world, entity, ticks) {
            continue;
        }
        let Some(mut state) = ready(world, entity) else {
            continue;
        };
        let missed = parked.wake(entity);
        if missed > 0
            && let Some(vehicle) = world.get::<Vehicle>(entity)
        {
            rest(&vehicle.params, &mut state, dt * missed as f32);
        }
        let substeps = ticks.div_ceil(MAX_LOD_SUBSTEP_TICKS);
        jobs.push(Job {
            entity,
            held: state.last_buttons,
            state,
            ai: world.get::<VehicleAi>(entity).filter(|_| !online).copied(),
            input: world
                .get::<VehicleControls>(entity)
                .filter(|_| !online)
                .map_or_else(MoveInput::default, |c| c.input()),
            running,
            still: false,
            substeps,
            dt: dt * ticks as f32 / substeps as f32,
            crashes: Vec::new(),
        });
    }
    // Un véhicule ne lit que le décor fixe et le vent, jamais ses voisins : l'ordre et le
    // nombre de fils ne changent rien au résultat.
    // Un par un : les plus proches, les plus chers, se suivent souvent et tiendraient sur un fil.
    let shared = &*world;
    se_core::par_for_each_mut(&mut jobs, 1, |_, job| job.run(shared));
    for job in jobs.drain(..) {
        settle(world, job.entity, job.state);
        press_buttons(world, &job);
        let ticks = (job.dt * job.substeps as f32 / dt).round() as u32;
        parked.note(world, job.entity, job.still, ticks);
        note(world, job.entity, job.crashes);
        if let Some(ai) = job.ai {
            world.entity_mut(job.entity).insert(ai);
        }
    }
    world.insert_resource(Jobs(jobs));
    world.insert_resource(parked);
    dig::settle(world);
    crate::soft::leave_ruts(world, dt);
    vehicle_collisions(world, dt);
    damage_system(world);
    eject_occupants(world, dt);
    place_passengers(world);
    seat_bodies(world, dt, false, |world, entity, _| {
        world
            .get::<VehicleState>(entity)
            .map_or((0.0, 0.0), |s| (s.steer, s.velocity.length()))
    });
    refresh(world);
    crate::wash::update_washes(world, |_| 0.0);
}

/// Pose chaque passager (`Seated`) à sa place dans son véhicule ; un passager dont le
/// véhicule a disparu redevient libre.
pub fn place_passengers(world: &mut World) {
    if !any::<Seated>(world) {
        return;
    }
    let seated: Vec<(Entity, Seated)> = world
        .query::<(Entity, &Seated)>()
        .iter(world)
        .map(|(e, s)| (e, *s))
        .collect();
    if seated.is_empty() {
        return;
    }
    let vehicles: HashMap<EntityId, (Vehicle, VehicleState)> = world
        .query::<(&EntityId, &Vehicle, Option<&VehicleState>)>()
        .iter(world)
        .map(|(id, v, s)| (*id, (v.clone(), s.copied().unwrap_or_default())))
        .collect();
    for (entity, s) in seated {
        match vehicles.get(&s.vehicle) {
            Some((vehicle, state)) => {
                let pose = seat_transform(vehicle, state, usize::from(s.seat));
                let mut e = world.entity_mut(entity);
                if let Some(mut t) = e.get_mut::<Transform3d>() {
                    t.set_position(pose.position());
                    t.rotation = pose.rotation;
                } else {
                    e.insert(pose);
                }
            }
            None => {
                world.entity_mut(entity).remove::<Seated>();
            }
        }
    }
}

/// Côté serveur : tout véhicule est répliqué (créé par une scène, un script ou le MCP).
pub fn replicate_vehicles(world: &mut World) {
    let new: Vec<Entity> = world
        .query_filtered::<Entity, (With<Vehicle>, Without<Replicated>)>()
        .iter(world)
        .collect();
    for entity in new {
        world.entity_mut(entity).insert(Replicated);
    }
    // Une voie sert à la prédiction du conducteur : il la lui faut tout entière.
    let rails: Vec<Entity> = world
        .query_filtered::<Entity, (With<RailTrack>, Without<Everywhere>)>()
        .iter(world)
        .collect();
    for entity in rails {
        world.entity_mut(entity).insert((Replicated, Everywhere));
    }
    replicate_rigging(world);
}

/// Pose des remorques, du bras et des motos cabrées, pour ceux qui ne conduisent pas.
fn replicate_rigging(world: &mut World) {
    let changed: Vec<(Entity, Rigging)> = world
        .query::<(Entity, &Vehicle, &VehicleState, Option<&Rigging>)>()
        .iter(world)
        .filter_map(|(e, v, s, old)| {
            let VehicleParams::Built(b) = &v.params else {
                return None;
            };
            let land = &b.land;
            if land.units.is_empty() && land.bike.is_none() {
                return None;
            }
            let links = land.arm.as_ref().map_or(0, |a| a.links.len());
            let now = Rigging::of(&s.land, land.trailers.len(), links, (s.pitch, s.roll));
            (old.map_or(!now.is_rest(), |old| *old != now)).then_some((e, now))
        })
        .collect();
    for (entity, rigging) in changed {
        world.entity_mut(entity).insert(rigging);
    }
}

/// Installe les véhicules dans un moteur local (client, éditeur, tests) : composants, sol
/// par défaut (plat) s'il n'y en a pas, système à pas fixe. Sans effet si déjà fait.
///
/// # Errors
/// Nom de composant déjà pris.
pub fn install(engine: &mut Engine) -> Result<(), EcsError> {
    if engine.registry.contains("Vehicle") {
        return Ok(());
    }
    register_vehicle_components(&mut engine.registry)?;
    if engine.world.get_resource::<GroundResource>().is_none() {
        engine.world.insert_resource(GroundResource::default());
    }
    // Les véhicules vivent dans le monde physique commun (phase 114).
    let physics = engine
        .world
        .get_resource::<Physics3dConfig>()
        .copied()
        .unwrap_or_default();
    install_physics3d(engine, physics)?;
    engine.world.init_resource::<se_physics::BulletImpacts>();
    engine
        .world
        .get_resource_or_insert_with(SessionHooks::default)
        .reset("parked", |world, _| {
            world.insert_resource(Parked::default())
        });
    engine.add_fixed_systems(vehicle_step_system);
    engine.add_fixed_systems(crate::wake::wake_system);
    engine.add_fixed_systems(crate::block::warm_engines);
    Ok(())
}

/// [`install_server`] déjà fait.
#[derive(se_ecs::resource::Resource)]
struct ServerInstalled;

/// Comme [`install`], plus la réplication automatique des véhicules (serveur).
///
/// # Errors
/// Nom de composant déjà pris.
pub fn install_server(engine: &mut Engine) -> Result<(), EcsError> {
    install(engine)?;
    if !engine.world.contains_resource::<ServerInstalled>() {
        engine.world.insert_resource(ServerInstalled);
        engine.add_fixed_systems(replicate_vehicles);
    }
    Ok(())
}

/// Composants de véhicule répliqués vers les clients (le conducteur relit les paramètres).
pub const REPLICATED_COMPONENTS: &[&str] = &[
    "Vehicle",
    "VehicleHull",
    "VehicleRigging",
    "VehicleLights",
    "VehicleEquipment",
    "VehicleMechanics",
    "VehicleGears",
    "EngineHeat",
    "RailTrack",
    "VehicleDamage",
    "VehicleDebris",
    "BlackBox",
    "Seated",
];

/// Ajoute les composants de véhicule à la réplication.
///
/// # Errors
/// Composant pas enregistré dans `registry` (appeler [`install_server`] avant).
pub fn add_replication(
    replication: &mut se_net::ReplicationRegistry,
    registry: &ComponentRegistry,
) -> Result<(), se_net::NetError> {
    for name in REPLICATED_COMPONENTS {
        replication.add(name, registry)?;
    }
    Ok(())
}
