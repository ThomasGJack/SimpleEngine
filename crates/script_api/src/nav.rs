//! `nav.*` : déplacer un personnage en contournant les obstacles (`se_nav`).

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_command::{EntityId, Signal, Signals};
use se_ecs::{ComponentRegistry, Transform3d};
use se_nav::{CrowdSettings, NavAgent, NavConfig, NavState, NavWorld, Rng, build_nav_world};
use se_script::api;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Args, Functions, find, json, set_component};

/// Marge autour de la scène quand le terrain de marche est construit tout seul (m).
const MARGIN: f32 = 20.0;
/// Demi-taille maximale du terrain construit tout seul (m).
const MAX_AUTO_EXTENT: f32 = 250.0;

pub(crate) const FUNCTIONS: Functions = &[
    (
        api(
            "nav",
            "build",
            &[("half_size", "number"), ("center", "Vec3?")],
            "",
            "Prépare le terrain de marche sur un carré (demi-taille en mètres). Inutile pour un petit monde : nav.go_to le fait tout seul.",
            "nav.build(60)",
        ),
        build,
    ),
    (
        api(
            "nav",
            "go_to",
            &[("id", "EntityId"), ("target", "Vec3"), ("speed", "number?")],
            "",
            "Envoie une entité à un endroit en contournant les obstacles (NavObstacle) ; on_arrive est appelé à la fin.",
            "function on_start(self: EntityId)\n    nav.go_to(self, { 3, 0, 3 }, 6)\nend\nfunction on_arrive(self: EntityId, reached: boolean)\n    log.info(\"arrivé :\", reached)\nend",
        ),
        go_to,
    ),
    (
        api(
            "nav",
            "stop",
            &[("id", "EntityId")],
            "",
            "Arrête une entité là où elle est.",
            "nav.go_to(self, { 5, 0, 5 })\nnav.stop(self)",
        ),
        stop,
    ),
    (
        api(
            "nav",
            "state",
            &[("id", "EntityId")],
            "\"idle\" | \"moving\" | \"waiting\" | \"arrived\" | \"unreachable\"",
            "Où en est le trajet d'une entité.",
            "nav.go_to(self, { 5, 0, 5 })\nlog.info(\"trajet\", nav.state(self))",
        ),
        state,
    ),
    (
        api(
            "nav",
            "path",
            &[("from", "Vec3"), ("to", "Vec3")],
            "{Vec3}?",
            "Points de passage d'un chemin, ou nil s'il n'y en a pas.",
            "local chemin = nav.path({ 0, 0, 0 }, { 8, 0, 4 })\nif chemin then log.info(#chemin, \"points\") end",
        ),
        path,
    ),
    (
        api(
            "nav",
            "nearest",
            &[("point", "Vec3"), ("radius", "number?")],
            "Vec3?",
            "Point où l'on peut marcher le plus proche (10 m autour par défaut), ou nil.",
            "local p = nav.nearest({ 2, 0, 2 })\nif p then log.info(\"libre en\", p[1], p[3]) end",
        ),
        nearest,
    ),
    (
        api(
            "nav",
            "random_point",
            &[("center", "Vec3"), ("radius", "number")],
            "Vec3?",
            "Point au hasard où l'on peut marcher, ou nil s'il n'y en a pas.",
            "local p = nav.random_point({ 0, 0, 0 }, 15)\nif p then nav.go_to(self, p) end",
        ),
        random_point,
    ),
];

/// Trajet demandé par un script : `on_arrive` est appelé quand il se termine.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NavTrip {
    /// Arrivées de l'agent au départ du trajet.
    arrivals: u32,
}

/// Tirage au sort de `nav.random_point`, le même à chaque partie.
#[derive(Resource)]
struct NavRandom(Rng);

/// Même suite de tirages pour l'enregistrement et la relecture d'une partie.
pub(crate) fn seed_random(world: &mut World, seed: u64) {
    world.insert_resource(NavRandom(Rng::new(seed)));
}

fn flat(v: Vec3) -> Vec2 {
    Vec2::new(v.x, v.z)
}

fn build_square(world: &mut World, center: Vec2, half: Vec2) -> Result<(), String> {
    let config = NavConfig {
        min: (center - half).to_array(),
        max: (center + half).to_array(),
        ..NavConfig::default()
    };
    build_nav_world(world, config, CrowdSettings::default())
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Terrain de marche, construit autour de la scène s'il n'existe pas encore.
fn ensure(world: &mut World, points: &[Vec3]) -> Result<(), String> {
    if world.get_resource::<NavWorld>().is_some() {
        return Ok(());
    }
    let mut query = world.query::<&Transform3d>();
    let (mut min, mut max) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
    for p in query
        .iter(world)
        .map(|t| t.translation)
        .filter(|p| flat(*p).abs().max_element() <= MAX_AUTO_EXTENT)
        .chain(points.iter().copied())
    {
        min = min.min(flat(p));
        max = max.max(flat(p));
    }
    let half = ((max - min) * 0.5 + Vec2::splat(MARGIN)).min(Vec2::splat(MAX_AUTO_EXTENT + MARGIN));
    build_square(world, (min + max) * 0.5, half)
}

fn mesh<T>(world: &World, f: impl FnOnce(&se_nav::NavMesh) -> T) -> Result<T, String> {
    world
        .get_resource::<NavWorld>()
        .map(|n| f(&n.mesh))
        .ok_or_else(|| "terrain de marche absent : appeler nav.build".to_owned())
}

fn on_ground(mesh: &se_nav::NavMesh, p: Vec2) -> Vec3 {
    Vec3::new(p.x, mesh.height(p), p.y)
}

fn build(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let half = a.number("half_size").unwrap_or_default();
    if !(1.0..=2000.0).contains(&half) {
        return Err(format!("half_size = {half} (entre 1 et 2000 m)"));
    }
    let center = match a.value("center") {
        Some(_) => flat(a.vec3("center")?),
        None => Vec2::ZERO,
    };
    build_square(world, center, Vec2::splat(half))?;
    Ok(Value::Null)
}

fn go_to(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let id = a.id("id")?;
    let target = a.vec3("target")?;
    let e = find(world, id)?;
    if world.get::<Transform3d>(e).is_none() {
        return Err(format!(
            "l'entité {id} n'a pas de Transform3d : nav.go_to marche dans un monde 3D"
        ));
    }
    ensure(world, &[target])?;
    let mut agent = world.get::<NavAgent>(e).cloned().unwrap_or_default();
    if let Some(speed) = a.number("speed") {
        if !(speed.is_finite() && speed > 0.0) {
            return Err(format!("speed = {speed} (doit être > 0)"));
        }
        agent.speed = speed;
    }
    agent.destination = Some(target);
    agent.state = NavState::Waiting;
    agent.stuck_ticks = 0;
    let arrivals = agent.arrivals;
    set_component(world, registry, id, "NavAgent", &agent)?;
    world.entity_mut(e).insert(NavTrip { arrivals });
    Ok(Value::Null)
}

fn agent(world: &mut World, id: EntityId) -> Result<(Entity, NavAgent), String> {
    let e = find(world, id)?;
    let agent = world.get::<NavAgent>(e).cloned().ok_or_else(|| {
        format!("l'entité {id} ne se déplace pas encore : commencer par nav.go_to")
    })?;
    Ok((e, agent))
}

fn stop(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let id = a.id("id")?;
    let (e, mut agent) = agent(world, id)?;
    agent.destination = None;
    agent.state = NavState::Idle;
    set_component(world, registry, id, "NavAgent", &agent)?;
    world.entity_mut(e).remove::<NavTrip>();
    Ok(Value::Null)
}

fn state(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let e = find(world, a.id("id")?)?;
    json(world.get::<NavAgent>(e).map_or(NavState::Idle, |n| n.state))
}

fn path(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let (from, to) = (a.vec3("from")?, a.vec3("to")?);
    ensure(world, &[from, to])?;
    mesh(world, |m| {
        m.find_path(flat(from), flat(to)).ok().map(|route| {
            route
                .points
                .into_iter()
                .map(|p| on_ground(m, p))
                .collect::<Vec<_>>()
        })
    })
    .map(|points| json!(points))
}

fn nearest(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let point = a.vec3("point")?;
    let radius = a.number("radius").unwrap_or(10.0);
    ensure(world, &[point])?;
    mesh(world, |m| {
        m.nearest_walkable(flat(point), radius)
            .map(|p| on_ground(m, p))
    })
    .map(|p| json!(p))
}

fn random_point(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let center = a.vec3("center")?;
    let radius = a.number("radius").unwrap_or_default();
    ensure(world, &[center])?;
    world.get_resource_or_insert_with(|| NavRandom(Rng::new(136)));
    world.resource_scope::<NavRandom, _>(|world, mut random| {
        mesh(world, |m| {
            m.random_point(&mut random.0, flat(center), radius)
                .map(|p| on_ground(m, p))
        })
        .map(|p| json!(p))
    })
}

/// Système : fin des trajets demandés par les scripts.
pub(crate) fn report_arrivals(world: &mut World) {
    let mut query = world.query::<(Entity, &EntityId, &NavTrip, Option<&NavAgent>)>();
    let done: Vec<(Entity, EntityId, bool)> = query
        .iter(world)
        .filter_map(|(e, id, trip, agent)| {
            let reached = agent.is_some_and(|a| a.arrivals != trip.arrivals);
            // Sans destination ni arrivée : trajet abandonné par la navigation.
            let over = agent.is_none_or(|a| {
                reached || a.state == NavState::Unreachable || a.destination.is_none()
            });
            over.then_some((e, *id, reached))
        })
        .collect();
    if done.is_empty() {
        return;
    }
    for (e, _, _) in &done {
        world.entity_mut(*e).remove::<NavTrip>();
    }
    let mut signals = world.get_resource_or_insert_with(Signals::default);
    for (_, entity, reached) in done {
        signals.push(Signal::Arrive { entity, reached });
    }
}
