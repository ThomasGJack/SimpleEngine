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

pub(crate) fn install(ext: &mut ScriptExtensions) {
    // Le module n'est pas réservé et les noms sont des identifiants valides.
    let _ = ext.add(
        "liquid",
        "tank",
        Arc::new(|w, r, args| {
            let plan = tank_command(w, request(args)?)?;
            run(w, r, plan)
        }),
    );
    let _ = ext.add(
        "liquid",
        "surface",
        Arc::new(|w, r, args| {
            let plan = surface_command(w, request(args)?)?;
            run(w, r, plan)
        }),
    );
    let _ = ext.add(
        "liquid",
        "state",
        Arc::new(|w, _, args| {
            let id = args.get("id").and_then(Value::as_u64).map(EntityId);
            Ok(describe_state(w, id))
        }),
    );
    let _ = ext.add(
        "liquid",
        "optics",
        Arc::new(|w, _, args| {
            let liquid = args
                .as_str()
                .or_else(|| args.get("liquid").and_then(Value::as_str))
                .ok_or("« liquid » manquant (texte attendu)")?;
            describe_optics(
                w,
                liquid,
                &numbers(&args, "angles", &[0.0]),
                &numbers(&args, "meters", &[0.1]),
            )
        }),
    );
}
