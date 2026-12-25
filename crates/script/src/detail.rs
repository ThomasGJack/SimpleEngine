//! API Luau `detail` (phase 184) : budget de temps des simulations.
//!
//! ```lua
//! detail.settings({ system = "physics", ms = 3 })
//! ```

use std::sync::Arc;

use bevy_ecs::world::World;
use se_detail::{describe, settings_command, settle};
use se_ecs::ComponentRegistry;
use serde_json::Value;

use crate::ScriptExtensions;
use crate::destruction::request;
use crate::spec::{ApiFunction, ApiSpec, api};

fn settings(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = settings_command(world, request(args)?)?;
    plan.command
        .apply_forward(world, registry)
        .map_err(|e| e.to_string())?;
    Ok(settle(world))
}

fn state(world: &mut World, _: &ComponentRegistry, _: Value) -> Result<Value, String> {
    Ok(describe(world))
}

const RESULT: &str = "{settings: any, pools: {any}, systems: {any}, others: {any}, tick_stages: {any}, eased: any, missed: {string}}";

const SETTINGS: ApiSpec = api(
    "detail",
    "settings",
    &[(
        "args",
        "{frame_ms: number?, game_ms: number?, system: string?, ms: number?, everything: boolean?}",
    )],
    RESULT,
    "Limite le temps d'une image (frame_ms), des règles du jeu (game_ms) ou d'une famille de simulations (system et ms) ; 0 retire la limite. eased dit ce qui est allégé et l'erreur que cela coûte.",
    "local etat = detail.settings({ system = \"physics\", ms = 3 })\nlog.info(\"allégé :\", etat.eased)",
);

const STATE: ApiSpec = api(
    "detail",
    "state",
    &[("args", "{}")],
    RESULT,
    "Coût, niveau et erreur de chaque simulation à détail variable, et ce qui est allégé faute de temps.",
    "for _, systeme in detail.state({}).systems do\n    log.info(systeme.label, systeme.planned_ms, \"ms\")\nend",
);

pub(crate) fn install(ext: &mut ScriptExtensions) {
    type Call = fn(&mut World, &ComponentRegistry, Value) -> Result<Value, String>;
    let calls: [(&ApiSpec, Call); 2] = [(&SETTINGS, settings), (&STATE, state)];
    for (spec, f) in calls {
        // Les noms et les types sont constants, vérifiés par les tests.
        let _ = ext.add_described(ApiFunction::from(spec), Arc::new(f));
    }
}
