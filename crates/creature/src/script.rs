//! API Luau `creature` : donner un ordre à une créature, la bousculer, lire son état.

use std::sync::Arc;

use glam::Vec3;
use se_ecs::world::{Mut, World};
use se_ecs::{ComponentRegistry, EntityId, find_entity};
use se_physics::Physics3d;
use se_script::{ApiFunction, ApiSpec, ScriptExtensions, api};
use serde_json::{Value, json};

use crate::gait::Stance;
use crate::lessons::Lessons;
use crate::system::{CreatureBody, CreatureLife, CreatureWalk, Creatures};

const WALK: ApiSpec = api(
    "creature",
    "walk",
    &[(
        "args",
        "{entity: EntityId, speed: number?, aside: number?, turn: number?, goal: {number}?, follow: EntityId?, stop: number?}",
    )],
    "boolean",
    "Dit à une créature où aller : vers un but, derrière une entité, ou à une vitesse (m/s, rad/s). Sans rien d'autre que entity, elle s'arrête.",
    "for _, id in world.query({ \"CreatureBody\" }) do creature.walk({ entity = id, goal = { 10, 0, -5 } }) end",
);

const PUSH: ApiSpec = api(
    "creature",
    "push",
    &[("args", "{entity: EntityId, velocity: {number}}")],
    "boolean",
    "Bouscule une créature : velocity (m/s) s'ajoute à la vitesse de tout son corps.",
    "for _, id in world.query({ \"CreatureBody\" }) do creature.push({ entity = id, velocity = { 0.8, 0, 0 } }) end",
);

const STATE: ApiSpec = api(
    "creature",
    "state",
    &[("entity", "EntityId")],
    "{stance: string, falls: number, speed: number, walked: number, arrived: boolean, legs: number, mass: number, cruise_speed: number, problem: string?}",
    "État d'une créature : debout, tombée ou en train de se relever, vitesse, chemin parcouru, arrivée à son but.",
    "for _, id in world.query({ \"CreatureBody\" }) do log.info(creature.state(id).stance) end",
);

fn target(world: &mut World, args: &Value) -> Result<(EntityId, se_ecs::entity::Entity), String> {
    let id = args
        .as_u64()
        .or_else(|| args.get("entity").and_then(Value::as_u64))
        .filter(|i| *i > 0)
        .map(EntityId)
        .ok_or("entité attendue (nombre ≥ 1)")?;
    let found = find_entity(world, id).filter(|e| world.get::<CreatureBody>(*e).is_some());
    if let Some(entity) = found {
        return Ok((id, entity));
    }
    let mut query = world.query_filtered::<&EntityId, se_ecs::query::With<CreatureBody>>();
    let mut ids: Vec<u64> = query.iter(world).map(|i| i.0).collect();
    ids.sort_unstable();
    Err(if ids.is_empty() {
        format!(
            "{} n'est pas une créature, et la scène n'en a pas (outil MCP creature_create)",
            id.0
        )
    } else {
        format!(
            "{} n'est pas une créature ; existantes : {:?}",
            id.0,
            &ids[..ids.len().min(20)]
        )
    })
}

fn walk(world: &mut World, args: &Value) -> Result<Value, String> {
    let (_, entity) = target(world, args)?;
    let mut fields = args.as_object().cloned().unwrap_or_default();
    fields.remove("entity");
    let order: CreatureWalk = serde_json::from_value(Value::Object(fields))
        .map_err(|e| format!("creature.walk : {e}"))?;
    world.entity_mut(entity).insert(order);
    Ok(json!(true))
}

fn push_args(world: &mut World, args: &Value) -> Result<Value, String> {
    let (_, entity) = target(world, args)?;
    let kick: Vec3 = args
        .get("velocity")
        .ok_or("velocity manquant ({x, y, z} en m/s)")
        .and_then(|v| {
            serde_json::from_value(v.clone()).map_err(|_| "velocity : {x, y, z} attendu")
        })?;
    Ok(json!(kicked(world, entity, kick)))
}

fn kicked(world: &mut World, entity: se_ecs::entity::Entity, kick: Vec3) -> bool {
    if !world.contains_resource::<Physics3d>() || !world.contains_resource::<Creatures>() {
        return false;
    }
    world.resource_scope(|world, mut physics: Mut<'_, Physics3d>| {
        world
            .resource::<Creatures>()
            .push(&mut physics, entity, kick)
    })
}

/// Bouscule la créature `id` : `kick` (m/s) s'ajoute à la vitesse de tout son corps. `false` si
/// elle n'a pas de corps dans la physique.
pub fn push(world: &mut World, id: EntityId, kick: Vec3) -> bool {
    find_entity(world, id).is_some_and(|entity| kicked(world, entity, kick))
}

/// État d'une créature : posture, chutes, vitesse, corps et leçon.
///
/// # Errors
/// `args` ne désigne pas une créature ; le message liste celles qui existent.
pub fn state_json(world: &mut World, args: &Value) -> Result<Value, String> {
    let (id, entity) = target(world, args)?;
    let life = world
        .get::<CreatureLife>(entity)
        .copied()
        .unwrap_or_default();
    let body = world
        .get::<CreatureBody>(entity)
        .ok_or("créature disparue")?;
    let plan = &body.plan;
    let mut out = json!({
        "stance": match life.stance {
            Stance::Up => "debout",
            Stance::Down => "tombée",
            Stance::Rising => "se relève",
        },
        "falls": life.falls,
        "speed": life.speed,
        "walked": life.walked,
        "arrived": life.arrived,
        "legs": plan.legs.len(),
        "mass": plan.mass,
        "cruise_speed": plan.cruise_speed(),
    });
    let problem = world.get_resource::<Creatures>().and_then(|all| {
        all.problems()
            .find(|(e, _)| *e == entity)
            .map(|(_, t)| t.to_owned())
    });
    if let Some(text) = problem {
        out["problem"] = json!(text);
    }
    if let Some(lessons) = world.get_resource::<Lessons>() {
        if let Some(place) = lessons.place(id) {
            out["lesson"] = json!({ "step": "en attente", "place": place });
        } else if let Some(lesson) = lessons.of(id) {
            out["lesson"] = json!(lesson.progress());
        }
        if let Some(text) = lessons.trouble() {
            out["lesson_problem"] = json!(text);
        }
    }
    Ok(out)
}

/// Ajoute le module `creature` à l'API Luau.
pub fn install_script_api(world: &mut World) {
    let mut ext = world
        .remove_resource::<ScriptExtensions>()
        .unwrap_or_default();
    type Call = fn(&mut World, &Value) -> Result<Value, String>;
    let calls: [(&ApiSpec, Call); 3] = [(&WALK, walk), (&PUSH, push_args), (&STATE, state_json)];
    for (spec, f) in calls {
        let call =
            Arc::new(move |world: &mut World, _: &ComponentRegistry, args: Value| f(world, &args));
        let _ = ext.add_described(ApiFunction::from(spec), call);
    }
    world.insert_resource(ext);
}
