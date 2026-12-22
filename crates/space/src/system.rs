//! Un pas par tick : l'heure avance, chaque vaisseau vole, s'amarre ou se pose, puis tout est
//! placé dans le monde du jeu.

use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::world::World;
use glam::{DQuat, DVec3, EulerRot, Vec3};
use se_core::{Engine, FixedStep, SessionHooks, Tick};
use se_ecs::{EcsError, EntityId, Model3d, Parent, Transform3d, children_of, find_entity, root_of};
use se_physics::{Physics3d, QueryFilter3d, RayQuery3d};

use crate::cabin::{gravity_on_board, update_cabins};
use crate::components::{
    Docked, SpaceClock, SpaceFlight, SpacePart, SpaceSystem, SpaceTrack, Spaceship,
};
use crate::frame::Frame;
use crate::kepler::Motion;
use crate::pilot::{Goal, Phase, Target, joined_velocity, latches, longest_step};
use crate::ship::{Controls, Hold, ShipPlan, ShipState, step};
use crate::sky::Sky;

/// Pas (s) d'un vaisseau qui pousse, tourne ou traverse l'air.
const FINE: f64 = 0.05;
/// Pas (s) d'un vaisseau qui se laisse porter loin de tout.
const COAST: f64 = 20.0;
/// Pas calculés par tick au plus ; au-delà, le temps accéléré ralentit.
const MAX_STEPS: usize = 240;
/// En dessous (m), le relief compte.
const NEAR_GROUND: f64 = 3_000.0;
/// Vitesse (m/s) à laquelle deux vaisseaux s'écartent en se quittant.
const PART_SPEED: f64 = 0.4;

/// Ce que l'hôte décide pour l'espace.
#[derive(Resource, Debug, Clone, Copy)]
pub struct SpaceRules {
    /// Temps accéléré permis : non dès que deux joueurs partagent le monde.
    pub solo: bool,
    /// Serveur : prépare une entité pour l'envoi aux clients, `true` si elle se voit de loin.
    pub share: Option<fn(&mut World, Entity, bool)>,
}

impl Default for SpaceRules {
    fn default() -> Self {
        Self {
            solo: true,
            share: None,
        }
    }
}

/// Mesures et cache, refaits depuis l'ECS.
#[derive(Resource, Debug, Clone, Default)]
pub struct SpaceReport {
    /// Vitesse du temps obtenue au dernier tick.
    pub warp: f64,
    /// Pourquoi le système est arrêté.
    pub trouble: Option<String>,
    source: Option<SpaceSystem>,
    sky: Sky,
}

impl SpaceReport {
    /// Astres rangés du système en cours.
    #[must_use]
    pub fn sky(&self) -> &Sky {
        &self.sky
    }
}

/// Installe l'espace. À appeler juste avant la physique 3D.
///
/// # Errors
/// Nom de composant déjà pris.
pub fn install_space(engine: &mut Engine) -> Result<(), EcsError> {
    if engine.world.contains_resource::<SpaceReport>() {
        return Ok(());
    }
    crate::components::register_space_components(&mut engine.registry)?;
    engine.registry.link_entities("SpaceFlight", |value, map| {
        for path in ["/docked/to", "/pilot/goal/target"] {
            if let Some(slot) = value.pointer_mut(path)
                && let Some(id) = slot.as_u64().and_then(&mut *map)
            {
                *slot = id.into();
            }
        }
    });
    engine.registry.link_entities("Helm", |value, map| {
        if let Some(slot) = value.get_mut("pilot")
            && let Some(id) = slot.as_u64().and_then(&mut *map)
        {
            *slot = id.into();
        }
    });
    engine.world.insert_resource(SpaceReport::default());
    engine
        .world
        .get_resource_or_insert_with(SpaceRules::default);
    engine
        .world
        .get_resource_or_insert_with(SessionHooks::default)
        .reset("space", |world, _| {
            world.insert_resource(SpaceReport::default());
        });
    engine.add_fixed_systems(space_step.before(se_physics::physics3d_step));
    Ok(())
}

/// Le système de la scène et son horloge.
#[must_use]
pub fn system_of(world: &mut World) -> Option<(Entity, SpaceSystem, SpaceClock)> {
    world
        .query::<(Entity, &SpaceSystem, Option<&SpaceClock>)>()
        .iter(world)
        .min_by_key(|(e, ..)| *e)
        .map(|(e, s, c)| (e, s.clone(), c.copied().unwrap_or_default()))
}

/// Vaisseau en cours de calcul.
struct Flying {
    entity: Entity,
    id: EntityId,
    ship: Spaceship,
    flight: SpaceFlight,
    ground: f64,
    /// Placement par rapport au sol, quand le relief a été lu.
    pushed: DVec3,
}

/// Système exclusif : un tick de l'espace.
pub fn space_step(world: &mut World) {
    crate::helm::steer(world);
    tick_space(world, true);
}

/// Prépare tout de suite un vaisseau qui vient d'apparaître (état de vol, intérieur), sans que
/// le temps avance : un ordre peut suivre sa création.
pub(crate) fn ready(world: &mut World, ship: Entity) {
    let new = world.get::<Spaceship>(ship).is_some_and(|s| {
        (world.get::<SpaceFlight>(ship)).is_none_or(|f| s.cabin.is_some() && f.bay.is_none())
    });
    if new {
        tick_space(world, false);
    }
}

fn tick_space(world: &mut World, moving: bool) {
    let Some((holder, system, mut clock)) = system_of(world) else {
        return;
    };
    let Some(mut report) = world.remove_resource::<SpaceReport>() else {
        return;
    };
    let fresh = report.source.is_none();
    if report.source.as_ref() != Some(&system) {
        match system.sky() {
            Ok(sky) => {
                report.sky = sky;
                report.trouble = None;
            }
            Err(e) => report.trouble = Some(e),
        }
        report.source = Some(system.clone());
    }
    if report.trouble.is_none()
        && let Some(home) = report.sky.find(&system.home)
    {
        advance(
            world,
            &mut report,
            (holder, &system, &mut clock),
            (home, fresh, moving),
        );
    }
    world.insert_resource(report);
}

fn advance(
    world: &mut World,
    report: &mut SpaceReport,
    (holder, system, clock): (Entity, &SpaceSystem, &mut SpaceClock),
    (home, fresh, moving): (usize, bool, bool),
) {
    let rules = world
        .get_resource::<SpaceRules>()
        .copied()
        .unwrap_or_default();
    let tick = world.get_resource::<Tick>().map_or(0, |t| t.0) as f64;
    let dt = world
        .get_resource::<FixedStep>()
        .map_or(0.05, |s| f64::from(s.0));
    let place = (system.latitude, system.longitude);
    let sky = &report.sky;

    let mut ships = gather(world);
    let mut now = clock.at(tick);
    if fresh {
        // Scène chargée ou partie reprise : l'heure est celle des vaisseaux enregistrés.
        now = (ships.iter().map(|s| s.flight.time)).fold(clock.time, f64::max);
    }
    let frame = Frame::at(&sky.bodies()[home], place, now);
    for ship in &mut ships {
        if ship.flight.state.body.is_empty() {
            settle(world, ship, sky, home, (&frame, now));
        }
        ship.ground = ground_under(world, ship, sky, home, &frame);
    }

    let warp = if rules.solo {
        system.warp
    } else {
        system.warp.min(1.0)
    };
    let wanted = if moving { dt * warp } else { 0.0 };
    let mut done = 0.0;
    for _ in 0..MAX_STEPS {
        let left = wanted - done;
        if left <= 1e-9 {
            break;
        }
        let small = ships
            .iter()
            .map(|s| calm(s, sky, now))
            .fold(COAST, f64::min);
        let h = if left < small * 1.5 {
            left.min(small.max(left.min(FINE * 1.5)))
        } else {
            small
        };
        fly_all(&mut ships, sky, (now, h));
        dock_all(&mut ships);
        now += h;
        done += h;
    }
    if moving {
        report.warp = if dt > 0.0 { done / dt } else { 0.0 };
    }

    // L'horloge ne change que si le temps change d'allure : rien à renvoyer aux clients sinon.
    if moving && ((clock.at(tick + 1.0) - now).abs() > 1e-6 || (clock.rate - done).abs() > 1e-9) {
        *clock = SpaceClock {
            time: now,
            tick: tick + 1.0,
            rate: done,
        };
        world.entity_mut(holder).insert(*clock);
    }
    if let Some(share) = rules.share {
        share(world, holder, true);
    }
    let frame = Frame::at(&sky.bodies()[home], place, now);
    let bodies = sky.motions(now);
    for ship in &mut ships {
        ship.flight.time = now;
        let at = sky.find(&ship.flight.state.body).unwrap_or(home);
        let away = bodies[at].position - bodies[home].position;
        store(world, ship, sky, (&frame, away), (tick, rules));
    }
    update_cabins(
        world,
        rules.share.map(|_| {
            (|world: &mut World, entity: Entity| {
                if let Some(share) = world.get_resource::<SpaceRules>().and_then(|r| r.share) {
                    share(world, entity, false);
                }
            }) as fn(&mut World, Entity)
        }),
    );
}

fn gather(world: &mut World) -> Vec<Flying> {
    let missing: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<Spaceship>>()
        .iter(world)
        .collect();
    for entity in missing {
        se_ecs::ensure_id(world, entity);
    }
    let mut ships: Vec<Flying> = world
        .query::<(Entity, &EntityId, &Spaceship, Option<&SpaceFlight>)>()
        .iter(world)
        .filter(|(_, _, ship, _)| ship.plan.validate().is_ok())
        .map(|(entity, id, ship, flight)| Flying {
            entity,
            id: *id,
            ship: ship.clone(),
            flight: flight.cloned().unwrap_or_default(),
            ground: 0.0,
            pushed: DVec3::ZERO,
        })
        .collect();
    ships.sort_unstable_by_key(|s| s.id);
    ships
}

/// Un vaisseau sans état part de l'endroit où il est posé dans la scène, réservoirs pleins.
fn settle(world: &World, ship: &mut Flying, sky: &Sky, home: usize, (frame, now): (&Frame, f64)) {
    let body = &sky.bodies()[home];
    let t = world
        .get::<Transform3d>(ship.entity)
        .copied()
        .unwrap_or_default();
    let bay = ship.flight.bay;
    let mut state = ship.ship.plan.fuelled();
    state.body.clone_from(&body.name);
    state.attitude = (frame.turn * t.quat().as_dquat()).normalize();
    let half = ship.ship.plan.length(&state) / 2.0;
    let center = t.position() - t.quat().as_dquat() * DVec3::Y * half;
    state.motion = frame.fixed(body, center);
    ship.flight.state = state;
    ship.flight.time = now;
    ship.flight.bay = bay;
    // Debout, les pieds au sol ou presque : il est posé.
    let feet = center.y - half;
    let ground = ground_under(world, ship, sky, home, frame);
    let above = ship.flight.state.motion.position.length() - body.radius - half - ground;
    if above.abs() < 1.0 || feet.abs() < 0.5 {
        ship.flight.state.landed = t.quat().mul_vec3(Vec3::Y).y > 0.95;
    }
}

/// Altitude (m) du sol sous un vaisseau proche du centre du monde ; ailleurs l'astre est lisse.
fn ground_under(world: &World, ship: &Flying, sky: &Sky, home: usize, frame: &Frame) -> f64 {
    let state = &ship.flight.state;
    let body = &sky.bodies()[home];
    let altitude = state.motion.position.length() - body.radius;
    if state.body != body.name || altitude > NEAR_GROUND {
        return 0.0;
    }
    let place = frame.to_world(state.motion.position);
    let Some(physics) = world.get_resource::<Physics3d>() else {
        return 0.0;
    };
    let origin = se_ecs::local_origin(place);
    let ray = RayQuery3d {
        origin: (place - origin).as_vec3(),
        dir: Vec3::NEG_Y,
        max_distance: NEAR_GROUND as f32 * 2.0,
    };
    let filter = QueryFilter3d::solid_ground().measured_from(origin);
    // Ni lui-même, ni un autre vaisseau, ni les caisses qui traînent : le décor.
    let hit = physics.cast_ray_where(&ray, &filter, &|e| {
        world.get::<Spaceship>(root_of(world, e)).is_none()
    });
    let Some(hit) = hit else { return 0.0 };
    let point = origin + hit.point.as_dvec3();
    frame.to_sky(point).length() - body.radius
}

/// Pas (s) que supporte ce vaisseau.
fn calm(ship: &Flying, sky: &Sky, now: f64) -> f64 {
    let flight = &ship.flight;
    if flight.docked.is_some() || flight.state.destroyed.is_some() {
        return COAST;
    }
    let c = &flight.controls;
    let idle = flight.pilot.is_idle();
    if idle && flight.state.landed && c.throttle <= 0.0 && !c.separate {
        return COAST;
    }
    let busy = c.throttle > 0.0
        || c.slide != DVec3::ZERO
        || c.turn != DVec3::ZERO
        || c.separate
        || (idle && flight.state.spin.length() > 1e-3)
        || (ship.ship.plan.piloting == crate::ship::Piloting::Arcade
            && !sky
                .find(&flight.state.body)
                .is_some_and(|i| crate::ship::in_orbit(&sky.bodies()[i], &flight.state.motion)));
    if busy && idle {
        return FINE;
    }
    let Some(body) = sky.find(&flight.state.body).map(|i| &sky.bodies()[i]) else {
        return FINE;
    };
    let altitude = flight.state.motion.position.length() - body.radius;
    if altitude < body.air.map_or(5_000.0, |a| a.top) {
        return FINE;
    }
    if idle {
        COAST
    } else {
        longest_step(&flight.pilot, now)
    }
}

fn fly_all(ships: &mut [Flying], sky: &Sky, (now, dt): (f64, f64)) {
    // Chacun vise l'autre là où il est maintenant : à 7 670 m/s, un pas de retard fait 380 m.
    let targets: Vec<Option<Target>> = (ships.iter())
        .map(|ship| match ship.flight.pilot.goal {
            Goal::Dock { target } => (ships.iter())
                .find(|s| s.id.0 == target && s.entity != ship.entity)
                .filter(|s| s.flight.state.destroyed.is_none())
                .and_then(|s| aim(sky, s, &ship.flight.state.body, now)),
            _ => None,
        })
        .collect();
    for (ship, target) in ships.iter_mut().zip(targets) {
        if ship.flight.docked.is_some() {
            continue;
        }
        let flight = &mut ship.flight;
        let plan = &ship.ship.plan;
        let mut controls = flight.controls;
        if !flight.pilot.is_idle() {
            controls = flight.pilot.fly(
                sky,
                plan,
                &flight.state,
                target.as_ref(),
                ship.ground,
                (now, dt),
            );
            flight.controls = controls;
            if flight.pilot.is_idle() {
                flight.controls = Controls {
                    hold: Hold::Steady,
                    ..Controls::default()
                };
            }
        }
        flight.reading = step(
            sky,
            plan,
            &mut flight.state,
            &controls,
            ship.ground,
            (now, dt),
        );
        ship.pushed = if flight.state.landed {
            DVec3::ZERO
        } else {
            flight.state.attitude * flight.reading.felt
        };
        // Le bouton de largage se relâche tout seul : un appui, un étage.
        flight.controls.separate = false;
    }
    // Un vaisseau amarré suit celui qui le porte.
    for i in 0..ships.len() {
        let Some(docked) = ships[i].flight.docked else {
            continue;
        };
        let Some(host) = ships.iter().position(|s| s.id == docked.to) else {
            ships[i].flight.docked = None;
            continue;
        };
        let leader = ships[host].flight.state.clone();
        let state = &mut ships[i].flight.state;
        let arm = leader.attitude * docked.offset;
        state.body = leader.body;
        state.motion.position = leader.motion.position + arm;
        state.motion.velocity = leader.motion.velocity + (leader.attitude * leader.spin).cross(arm);
        state.attitude = (leader.attitude * docked.turn).normalize();
        state.spin = docked.turn.inverse() * leader.spin;
        state.landed = false;
        ships[i].pushed = ships[host].pushed;
    }
}

/// Amarre de `ship` vue de l'astre `from`.
fn aim(sky: &Sky, ship: &Flying, from: &str, now: f64) -> Option<Target> {
    let state = &ship.flight.state;
    let (here, there) = (sky.find(from)?, sky.find(&state.body)?);
    let motion = sky.seen_from(&state.motion, there, here, now);
    let nose = state.attitude * DVec3::Y;
    let half = ship.ship.plan.length(state) / 2.0;
    (here == there).then_some(Target {
        motion,
        port: motion.position + nose * half,
        facing: nose,
    })
}

/// Deux nez face à face, presque arrêtés : les vaisseaux s'accrochent. Le plus lourd porte.
fn dock_all(ships: &mut [Flying]) {
    for i in 0..ships.len() {
        for j in 0..ships.len() {
            if i == j || !free_port(ships, i) || !free_port(ships, j) {
                continue;
            }
            let (a, b) = (&ships[i], &ships[j]);
            // Il faut que l'un des deux le demande : deux fusées rangées nez à nez restent libres.
            if a.flight.pilot.goal != (Goal::Dock { target: b.id.0 }) {
                continue;
            }
            let (sa, sb) = (&a.flight.state, &b.flight.state);
            if sa.body != sb.body {
                continue;
            }
            let (pa, na) = crate::pilot::port(&a.ship.plan, sa);
            let (pb, nb) = crate::pilot::port(&b.ship.plan, sb);
            let speed = sa.motion.velocity.distance(sb.motion.velocity);
            if !latches(pa.distance(pb), na.angle_between(-nb).to_degrees(), speed) {
                continue;
            }
            let (ma, mb) = (a.ship.plan.mass(sa), b.ship.plan.mass(sb));
            let common = joined_velocity((ma, sa.motion.velocity), (mb, sb.motion.velocity));
            ships[i].flight.pilot.phase = Phase::Done;
            ships[i].flight.controls = Controls::default();
            let (guest, host) = if ma <= mb { (i, j) } else { (j, i) };
            attach(ships, guest, host);
            ships[host].flight.state.motion.velocity = common;
        }
    }
}

fn free_port(ships: &[Flying], at: usize) -> bool {
    ships[at].flight.docked.is_none()
        && ships[at].flight.state.destroyed.is_none()
        && (ships.iter()).all(|s| s.flight.docked.is_none_or(|d| d.to != ships[at].id))
}

fn attach(ships: &mut [Flying], guest: usize, host: usize) {
    let leader = ships[host].flight.state.clone();
    let plan = ships[guest].ship.plan.clone();
    let state = &ships[guest].flight.state;
    // Nez contre nez, exactement dans l'axe, en gardant l'angle de contact autour de l'axe.
    let nose = leader.attitude * DVec3::Y;
    let turned = DQuat::from_rotation_arc(state.attitude * DVec3::Y, -nose) * state.attitude;
    let reach = ships[host].ship.plan.length(&leader) / 2.0 + plan.length(state) / 2.0;
    let mass = plan.mass(state);
    ships[guest].flight.docked = Some(Docked {
        to: ships[host].id,
        offset: DVec3::Y * reach,
        turn: (leader.attitude.inverse() * turned).normalize(),
    });
    ships[host].flight.state.cargo += mass;
}

/// Sépare un vaisseau amarré de celui qui le porte.
///
/// # Errors
/// Voir [`parted`].
pub fn undock(world: &mut World, id: EntityId) -> Result<(), String> {
    for (ship, flight) in parted(world, id)? {
        let entity = ship_entity(world, ship)?;
        world.entity_mut(entity).insert(flight);
    }
    Ok(())
}

/// État de deux vaisseaux juste après leur séparation. Chacun part de son côté : la quantité de
/// mouvement reste.
///
/// # Errors
/// Pas un vaisseau, ou rien d'amarré.
pub fn parted(world: &mut World, id: EntityId) -> Result<Vec<(EntityId, SpaceFlight)>, String> {
    let entity = ship_entity(world, id)?;
    let own = world.get::<SpaceFlight>(entity).and_then(|f| f.docked);
    let (guest, docked) = match own {
        Some(docked) => (id, docked),
        None => world
            .query::<(&EntityId, &SpaceFlight)>()
            .iter(world)
            .find_map(|(e, f)| Some((*e, f.docked.filter(|d| d.to == id)?)))
            .ok_or_else(|| format!("le vaisseau {} n'est amarré à rien", id.0))?,
    };
    let mut read = |id: EntityId| {
        let entity = ship_entity(world, id)?;
        let plan = world.get::<Spaceship>(entity).map(|s| s.plan.clone());
        let flight = world.get::<SpaceFlight>(entity).cloned();
        plan.zip(flight)
            .ok_or_else(|| "vaisseau disparu".to_owned())
    };
    let (guest_plan, mut flight) = read(guest)?;
    let (host_plan, mut leader) = read(docked.to)?;
    let away = flight.state.attitude * DVec3::NEG_Y;
    flight.docked = None;
    let mass = guest_plan.mass(&flight.state);
    leader.state.cargo = (leader.state.cargo - mass).max(0.0);
    let rest = host_plan.mass(&leader.state);
    leader.state.motion.velocity -= away * (PART_SPEED * mass / (mass + rest));
    flight.state.motion.velocity += away * (PART_SPEED * rest / (mass + rest));
    Ok(vec![(guest, flight), (docked.to, leader)])
}

/// Entité du vaisseau `id`.
///
/// # Errors
/// Elle n'existe pas ou n'est pas un vaisseau ; le message liste ceux qui existent.
pub fn ship_entity(world: &mut World, id: EntityId) -> Result<Entity, String> {
    if let Some(entity) = find_entity(world, id)
        && world.get::<Spaceship>(entity).is_some()
    {
        return Ok(entity);
    }
    let mut known: Vec<u64> = world
        .query_filtered::<&EntityId, bevy_ecs::query::With<Spaceship>>()
        .iter(world)
        .map(|i| i.0)
        .collect();
    known.sort_unstable();
    Err(format!(
        "vaisseau {} introuvable, vaisseaux existants : {known:?}",
        id.0
    ))
}

/// Placement, dans le monde, du nez d'un vaisseau.
#[must_use]
pub fn nose_transform(frame: &Frame, motion: &Motion, attitude: DQuat, nose: f64) -> Transform3d {
    let turn = (frame.turn.inverse() * attitude).normalize();
    let position = frame.to_world(motion.position) + turn * DVec3::Y * nose;
    let mut t = Transform3d::at(position);
    let (y, x, z) = turn.to_euler(EulerRot::YXZ);
    t.rotation = DVec3::new(x, y, z).as_vec3().map(f32::to_degrees);
    t
}

fn store(
    world: &mut World,
    ship: &Flying,
    sky: &Sky,
    (frame, away): (&Frame, DVec3),
    (tick, rules): (f64, SpaceRules),
) {
    let flight = &ship.flight;
    let state = &flight.state;
    let plan = &ship.ship.plan;
    let nose = plan.length(state) / 2.0;
    let seen = Motion {
        position: state.motion.position + away,
        velocity: state.motion.velocity,
    };
    let t = nose_transform(frame, &seen, state.attitude, nose);
    let before = world.get::<Transform3d>(ship.entity).copied();
    let near = before.is_some_and(|b| {
        state.landed
            && b.position().distance(t.position()) < 1e-4
            && b.quat().angle_between(t.quat()) < 1e-5
    });
    if !near {
        let scale = before.map_or(Vec3::ONE, |b| b.scale);
        world
            .entity_mut(ship.entity)
            .insert(Transform3d { scale, ..t });
    }
    if world.get::<SpaceFlight>(ship.entity) != Some(flight) {
        world.entity_mut(ship.entity).insert(flight.clone());
    }
    show_parts(world, ship.entity, plan, state, flight.controls.throttle);
    if let Some(share) = rules.share {
        share(world, ship.entity, true);
        for part in se_ecs::descendants_of(world, ship.entity) {
            share(world, part, false);
        }
        send_track(world, ship, sky, nose, tick);
    }
}

/// Fait partir les pièces des étages largués et règle les flammes.
fn show_parts(world: &mut World, ship: Entity, plan: &ShipPlan, state: &ShipState, throttle: f64) {
    for child in children_of(world, ship) {
        let Some(part) = world.get::<SpacePart>(child).copied() else {
            continue;
        };
        if part.stage < state.dropped && plan.stages.len() > 1 {
            world.despawn(child);
            continue;
        }
        if !part.flame {
            continue;
        }
        let burning = part.stage == state.dropped
            && throttle > 0.0
            && state.fuel.get(state.dropped).is_some_and(|f| *f > 0.0);
        let level = if burning {
            0.3 + 0.7 * throttle as f32
        } else {
            0.0
        };
        let Some(mut model) = world.get_mut::<Model3d>(child) else {
            continue;
        };
        if (model.tint[3] - level).abs() > 0.02 {
            model.tint[3] = level;
            if let Some(mut parent) = world.get_mut::<Parent>(child)
                && let Some(se_ecs::LocalTransform::D3(local)) = &mut parent.local
            {
                local.scale.y = plan.stages[state.dropped].length as f32 * level.max(0.001);
            }
        }
    }
}

/// Envoie la trajectoire : souvent quand elle change, rarement quand elle suit son orbite.
fn send_track(world: &mut World, ship: &Flying, sky: &Sky, nose: f64, tick: f64) {
    let flight = &ship.flight;
    let state = &flight.state;
    let track = SpaceTrack {
        body: state.body.clone(),
        time: flight.time,
        motion: state.motion,
        attitude: state.attitude,
        spin: if state.landed {
            DVec3::ZERO
        } else {
            state.spin
        },
        push: ship.pushed,
        landed: state.landed,
        nose,
        throttle: flight.controls.throttle,
        dropped: state.dropped,
        cabin: flight.bay.zip(gravity_on_board(&ship.ship, Some(flight))),
    };
    if let Some(old) = world.get::<SpaceTrack>(ship.entity) {
        let same = old.landed == track.landed
            && old.dropped == track.dropped
            && old.cabin == track.cabin
            && old.body == track.body;
        // Ce que montre un client qui prolonge l'ancienne trajectoire.
        let close = old.at(sky, track.time).is_some_and(|(_, m, q)| {
            m.position.distance(track.motion.position) < 0.005
                && q.angle_between(track.attitude) < 0.002
        });
        let quiet = (old.throttle - track.throttle).abs() < 0.02;
        if same && close && quiet {
            return;
        }
        // Une trajectoire part au plus tous les deux ticks.
        if same && (tick as u64) % 2 == 1 {
            return;
        }
    }
    world.entity_mut(ship.entity).insert(track);
}
