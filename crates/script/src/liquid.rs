//! API Luau `liquid` (phase 153) : cuves, étendues et lecture des liquides réels.
//!
//! ```lua
//! local cuve = liquid.tank({position = {0, 0, 0}, contents = {{liquid = "eau", liters = 200}}})
//! liquid.tank({id = cuve, outlet = {open = false}})
//! local glacon = liquid.state({id = self}).bodies[1].submerged_percent
//! ```

use std::sync::Arc;

use bevy_ecs::world::World;
use se_command::EntityId;
use se_ecs::ComponentRegistry;
use se_liquid::{Plan, describe_optics, describe_state, surface_command, tank_command};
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

fn numbers(args: &Value, key: &str, default: &[f64]) -> Vec<f64> {
    args.get(key).and_then(Value::as_array).map_or_else(
        || default.to_vec(),
        |v| v.iter().filter_map(Value::as_f64).collect(),
    )
}

fn tank(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = tank_command(world, request(args)?)?;
    run(world, registry, plan)
}

fn surface(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = surface_command(world, request(args)?)?;
    run(world, registry, plan)
}

fn state(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let id = args.get("id").and_then(Value::as_u64).map(EntityId);
    Ok(describe_state(world, id))
}

fn optics(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let liquid = args
        .get("liquid")
        .and_then(Value::as_str)
        .ok_or("« liquid » manquant (texte attendu)")?;
    describe_optics(
        world,
        liquid,
        &numbers(&args, "angles", &[0.0]),
        &numbers(&args, "meters", &[0.1]),
    )
}

const TANK: ApiSpec = api(
    "liquid",
    "tank",
    &[(
        "args",
        "{id: EntityId?, position: {number}?, size: {number}?, contents: {{liquid: string, liters: number}}?, add: {{liquid: string, liters: number}}?, outlet: {diameter: number?, length: number?, height: number?, open: boolean?, into: EntityId?}?, glass: boolean?}",
    )],
    "EntityId",
    "Crée ou modifie une cuve de vrais liquides, rangés par densité, et renvoie son identifiant.",
    "local cuve = liquid.tank({ size = { 1, 1, 1 }, contents = { { liquid = \"eau\", liters = 200 } } })\nliquid.tank({ id = cuve, add = { { liquid = \"huile de tournesol\", liters = 50 } } })",
);

const SURFACE: ApiSpec = api(
    "liquid",
    "surface",
    &[(
        "args",
        "{id: EntityId?, position: {number}?, size: {number}?, depth: number?, liquid: string?, wave_height: number?, flow: {number}?}",
    )],
    "EntityId",
    "Crée ou modifie un lac, une mer ou une rivière de n'importe quel liquide.",
    "local lac = liquid.surface({ position = { 0, 0, 0 }, size = { 40, 40 }, depth = 5, liquid = \"eau\" })\nlog.info(\"lac\", lac)",
);

const STATE: ApiSpec = api(
    "liquid",
    "state",
    &[("args", "{id: EntityId?}")],
    "{tanks: {any}, bodies: {any}, problems: {string}}",
    "Niveaux et débits des cuves, part immergée des objets, au dernier tick.",
    "for _, corps in liquid.state({}).bodies do\n    log.info(corps.id, corps.submerged_percent)\nend",
);

const OPTICS: ApiSpec = api(
    "liquid",
    "optics",
    &[(
        "args",
        "{liquid: string, angles: {number}?, meters: {number}?}",
    )],
    "any",
    "Reflet selon l'angle (degrés) et couleur selon l'épaisseur (mètres) d'un liquide.",
    "local eau = liquid.optics({ liquid = \"eau\", angles = { 0, 80 } })\nlog.info(\"reflet de face\", eau.reflectance_by_angle[\"0\"])",
);

pub(crate) fn install(ext: &mut ScriptExtensions) {
    type Call = fn(&mut World, &ComponentRegistry, Value) -> Result<Value, String>;
    let calls: [(&ApiSpec, Call); 4] = [
        (&TANK, tank),
        (&SURFACE, surface),
        (&STATE, state),
        (&OPTICS, optics),
    ];
    for (spec, f) in calls {
        // Les noms et les types sont constants, vérifiés par les tests.
        let _ = ext.add_described(ApiFunction::from(spec), Arc::new(f));
    }
}
