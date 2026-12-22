//! API Luau `structure` (phase 160) : éléments porteurs, effondrement, explosions, débris.
//!
//! ```lua
//! local immeuble = structure.object({kind = "building", floors = 5})
//! structure.blast({position = {0, 1, 0}, tnt = 50})
//! ```

use std::sync::Arc;

use bevy_ecs::world::World;
use se_command::EntityId;
use se_destruction::structure::build::{
    blast, clear_command, describe_structures, push, structure_command,
};
use se_ecs::ComponentRegistry;
use serde_json::{Value, json};

use crate::ScriptExtensions;
use crate::destruction::request;
use crate::spec::{ApiFunction, ApiSpec, api};

fn object(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let made = structure_command(world, registry, &request(args)?)?;
    made.plan
        .command
        .apply_forward(world, registry)
        .map_err(|e| e.to_string())?;
    Ok(json!(made.parts.iter().map(|p| p.0).collect::<Vec<_>>()))
}

fn shove(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    push(world, &request(args)?).map(|_| Value::Null)
}

fn explode(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    blast(world, &request(args)?).map(|_| Value::Null)
}

fn clear(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let (plan, count) = clear_command(world, &request(args)?)?;
    plan.command
        .apply_forward(world, registry)
        .map_err(|e| e.to_string())?;
    Ok(json!(count))
}

fn state(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let id = args.get("id").and_then(Value::as_u64).map(EntityId);
    Ok(describe_structures(world, id))
}

const OBJECT: ApiSpec = api(
    "structure",
    "object",
    &[(
        "args",
        "{id: EntityId?, kind: string?, name: string?, position: {number}?, size: {number}?, yaw: number?, material: string?, finish: string?, rebar: number?, tie: number?, resting: boolean?, load: number?, strength: number?, joint: number?, shell: number?, floors: number?, bays: {number}?, bay: number?, storey: number?, cast: boolean?, repair: boolean?}",
    )],
    "{EntityId}",
    "Crée un élément porteur (post, beam, slab, wall) ou un immeuble (building), rend porteuses les constructions des joueurs (pieces) ou un objet existant, ou répare. Renvoie les éléments touchés.",
    "local poteau = structure.object({ kind = \"post\", position = { 0, 0, -5 } })[1]\nstructure.object({ id = poteau, load = 20000 })",
);

const PUSH: ApiSpec = api(
    "structure",
    "push",
    &[(
        "args",
        "{id: EntityId, point: {number}?, force: {number}, seconds: number?}",
    )],
    "()",
    "Pousse un élément porteur avec une force en newtons, pendant un tick ou plus.",
    "local mur = structure.object({ kind = \"wall\", position = { 0, 0, -5 } })[1]\nstructure.push({ id = mur, force = { 0, 0, 5000 }, seconds = 1 })",
);

const BLAST: ApiSpec = api(
    "structure",
    "blast",
    &[("args", "{position: {number}, tnt: number?}")],
    "()",
    "Explosion : l'onde de choc pousse les éléments porteurs autour ; tnt est en kilogrammes.",
    "structure.object({ kind = \"wall\", position = { 0, 0, -5 } })\nstructure.blast({ position = { 0, 1, 0 }, tnt = 20 })",
);

const CLEAR: ApiSpec = api(
    "structure",
    "clear",
    &[(
        "args",
        "{id: EntityId?, position: {number}?, radius: number?}",
    )],
    "number",
    "Déblaie les morceaux détachés et les éléments tombés d'une zone, d'un objet ou de la scène ; renvoie leur nombre.",
    "local retires = structure.clear({ position = { 0, 0, 0 }, radius = 8 })\nlog.info(retires, \"débris déblayés\")",
);

const STATE: ApiSpec = api(
    "structure",
    "state",
    &[("args", "{id: EntityId?}")],
    "{totals: any, most_loaded: {any}, fallen: {EntityId}, broken: {EntityId}, breaks: {any}, problems: {any}}",
    "Part de la résistance employée par chaque élément (used, 1 = rupture), éléments tombés et brisés, dernières ruptures.",
    "for _, piece in structure.state({}).most_loaded do\n    log.info(piece.name, piece.used)\nend",
);

pub(crate) fn install(ext: &mut ScriptExtensions) {
    type Call = fn(&mut World, &ComponentRegistry, Value) -> Result<Value, String>;
    let calls: [(&ApiSpec, Call); 5] = [
        (&OBJECT, object),
        (&PUSH, shove),
        (&BLAST, explode),
        (&CLEAR, clear),
        (&STATE, state),
    ];
    for (spec, f) in calls {
        // Les noms et les types sont constants, vérifiés par les tests.
        let _ = ext.add_described(ApiFunction::from(spec), Arc::new(f));
    }
}
