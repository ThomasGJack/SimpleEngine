//! API Luau `wind` (phase 158) : régler et mesurer le vent, poser ventilateurs et drapeaux.
//!
//! ```lua
//! wind.set({beaufort = 10, from = "ouest"})
//! local tornade = wind.source({kind = "tornado", position = {0, 0, 40}})
//! if wind.at({0, 1, 0}).speed > 15 then log.warn("on s'accroche !") end
//! ```

use std::sync::Arc;

use se_command::EntityId;
use se_ecs::ComponentRegistry;
use se_ecs::world::World;
use se_wind::{Plan, cloth_command, describe_at, describe_state, source_command, wind_command};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::ScriptExtensions;
use crate::spec::{ApiFunction, ApiSpec, api};

fn request<T: DeserializeOwned>(args: Value) -> Result<T, String> {
    serde_json::from_value(args).map_err(|e| e.to_string())
}

fn run(world: &mut World, registry: &ComponentRegistry, plan: Plan) -> Result<Value, String> {
    plan.command
        .apply_forward(world, registry)
        .map_err(|e| e.to_string())?;
    Ok(json!(plan.id))
}

fn set(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = wind_command(world, &request(args)?)?;
    run(world, registry, plan)
}

fn source(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = source_command(world, request(args)?)?;
    run(world, registry, plan)
}

fn cloth(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = cloth_command(world, request(args)?)?;
    run(world, registry, plan)
}

fn at(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let p: [f32; 3] = serde_json::from_value(args)
        .map_err(|_| "position attendue : {x, y, z}, en mètres".to_owned())?;
    describe_at(world, p.into())
}

fn push(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let id = args
        .as_u64()
        .ok_or("identifiant d'entité attendu, par exemple self")?;
    let mut state = describe_state(world, Some(EntityId(id)))?;
    Ok(state["body"].take())
}

const SET: ApiSpec = api(
    "wind",
    "set",
    &[(
        "args",
        "{beaufort: number?, from: string?, speed: number?, x: number?, z: number?, gusts: number?, ground: string?}",
    )],
    "EntityId",
    "Règle le vent : force de 0 à 12 (Beaufort) et point cardinal d'où il vient, ou vitesse en m/s.",
    "wind.set({ beaufort = 7, from = \"ouest\", ground = \"plaine\" })",
);

const SOURCE: ApiSpec = api(
    "wind",
    "source",
    &[(
        "args",
        "{id: EntityId?, name: string?, kind: string?, position: {number}?, direction: {number}?, radius: number?, speed: number?, height: number?, on: boolean?}",
    )],
    "EntityId",
    "Crée ou modifie un vent local : \"fan\" (ventilateur), \"rotor\" (hélicoptère) ou \"tornado\".",
    "local ventilo = wind.source({ kind = \"fan\", position = { 0, 1, 0 }, direction = { 0, 0, 1 }, speed = 12 })\nwind.source({ id = ventilo, on = false })",
);

const CLOTH: ApiSpec = api(
    "wind",
    "cloth",
    &[(
        "args",
        "{id: EntityId?, name: string?, position: {number}?, yaw: number?, size: {number}?, pins: string?, fabric: string?, density: number?, stretch: number?, bend: number?, colors: {{number}}?}",
    )],
    "EntityId",
    "Crée ou modifie un tissu dans le vent : \"side\" (drapeau), \"top\" (rideau) ou \"corners\" (voile) ; fabric : jersey, toile, polyester, laine, cuir ou soie.",
    "local drapeau = wind.cloth({ position = { 0, 6, 0 }, size = { 1.8, 1.2 }, colors = { { 0, 0.1, 0.5 }, { 1, 1, 1 }, { 0.8, 0, 0.05 } } })\nlog.info(\"drapeau\", drapeau)",
);

const AT: ApiSpec = api(
    "wind",
    "at",
    &[("position", "{number}")],
    "{speed: number, wind: {number}, mean_speed: number, mean_wind: {number}, beaufort: number, exposure: number, storm_outflow: number, height: number, position: {number}, sound: {roar: number, whistle: number, whistle_hz: number, leaves: number}}",
    "Vent en un point (m/s) ; exposure vaut 1 à découvert et 0 à l'abri, sound donne la force du souffle, du sifflement et du feuillage (0 à 1).",
    "function on_start(self: EntityId)\n    wind.set({ beaufort = 5, from = \"nord\" })\n    timer.after(0.5, \"mesurer\")\nend\nfunction mesurer(self: EntityId)\n    log.info(\"vent\", wind.at({ 0, 2, 0 }).speed)\nend",
);

const PUSH: ApiSpec = api(
    "wind",
    "push",
    &[("id", "EntityId")],
    "{newtons: number, weight: number, force: {number}, wind: {number}, velocity: {number}, id: EntityId}",
    "Poussée du vent sur un objet, en newtons, avec son poids pour comparer.",
    "function on_start(self: EntityId)\n    wind.set({ beaufort = 10, from = \"ouest\" })\n    timer.after(0.5, \"mesurer\")\nend\nfunction mesurer(self: EntityId)\n    local vent = wind.push(self)\n    if vent.newtons > vent.weight then\n        log.warn(\"il s'envole\")\n    end\nend",
);

pub(crate) fn install(ext: &mut ScriptExtensions) {
    type Call = fn(&mut World, &ComponentRegistry, Value) -> Result<Value, String>;
    let calls: [(&ApiSpec, Call); 5] = [
        (&SET, set),
        (&SOURCE, source),
        (&CLOTH, cloth),
        (&AT, at),
        (&PUSH, push),
    ];
    for (spec, f) in calls {
        // Les noms et les types sont constants, vérifiés par les tests.
        let _ = ext.add_described(ApiFunction::from(spec), Arc::new(f));
    }
}
