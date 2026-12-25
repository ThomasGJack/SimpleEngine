//! API Luau `destruction` (phase 119) : objets cassables, corps mous, coups et mesures.
//!
//! ```lua
//! local vitre = destruction.object({kind = "pane", position = {0, 1, 0}})
//! destruction.hit({id = vitre, speed = 20, mass = 0.5})
//! destruction.weaken({id = poutre, strength = 0.3})
//! ```

use std::sync::Arc;

use bevy_ecs::world::World;
use se_command::{EntityId, entity_by_id};
use se_destruction::lab::{BenchRequest, bench_command};
use se_destruction::{Plan, describe_state, object_command, settings_command, soft_command};
use se_ecs::ComponentRegistry;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::ScriptExtensions;
use crate::spec::{ApiFunction, ApiSpec, api};

pub(crate) fn request<T: DeserializeOwned>(args: Value) -> Result<T, String> {
    serde_json::from_value(args).map_err(|e| e.to_string())
}

fn run(world: &mut World, registry: &ComponentRegistry, plan: Plan) -> Result<Value, String> {
    plan.command
        .apply_forward(world, registry)
        .map_err(|e| e.to_string())?;
    Ok(json!(plan.id))
}

fn object(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = object_command(world, registry, request(args)?)?;
    run(world, registry, plan)
}

fn soft(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = soft_command(world, registry, request(args)?)?;
    run(world, registry, plan)
}

fn bench(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let (plan, _) = bench_command(world, registry, &request(args)?)?;
    run(world, registry, plan)
}

fn test(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let test = request::<BenchRequest>(args)?.test(world)?;
    let report = se_destruction::lab::run(&se_destruction::library(world)?, &test)?;
    serde_json::to_value(report).map_err(|e| e.to_string())
}

fn settings(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = settings_command(world, request(args)?)?;
    run(world, registry, plan)
}

fn hit(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let out = se_destruction::hit(world, &request(args)?)?;
    Ok(out["breaks"].clone())
}

fn weaken(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let id = args
        .get("id")
        .and_then(Value::as_u64)
        .map(EntityId)
        .ok_or("« id » manquant : l'objet cassable à affaiblir")?;
    let strength = args
        .get("strength")
        .and_then(Value::as_f64)
        .ok_or("« strength » manquant : part de la résistance qui reste, de 0 à 1")?;
    let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
    if se_destruction::weaken(world, entity, strength as f32) {
        Ok(Value::Null)
    } else {
        Err(format!(
            "l'entité {id} n'est pas cassable : destruction.object({{ id = {id} }}) la rend cassable"
        ))
    }
}

fn state(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let id = args.get("id").and_then(Value::as_u64).map(EntityId);
    Ok(describe_state(world, id))
}

const OBJECT: ApiSpec = api(
    "destruction",
    "object",
    &[(
        "args",
        "{id: EntityId?, kind: string?, name: string?, position: {number}?, size: {number}?, yaw: number?, material: string?, finish: string?, pieces: number?, shell: number?, anchors: string?, strength: number?, joint: number?, grain: string?, seed: number?, movable: boolean?, repair: boolean?}",
    )],
    "EntityId",
    "Crée un objet cassable (wall, pane, floor, crate, vase, block), rend cassable un objet existant ou le répare. Sa résistance est celle de sa matière réelle.",
    "local mur = destruction.object({ kind = \"wall\", position = { 0, 0, -5 }, size = { 4, 2.5, 0.2 } })\ndestruction.object({ id = mur, pieces = 80 })",
);

const HIT: ApiSpec = api(
    "destruction",
    "hit",
    &[(
        "args",
        "{id: EntityId, point: {number}?, direction: {number}?, speed: number?, mass: number?, radius: number?, material: string?, by: EntityId?}",
    )],
    "boolean",
    "Frappe un objet cassable au prochain tick ; renvoie vrai s'il va céder.",
    "local vase = destruction.object({ kind = \"vase\", position = { 0, 1, 0 } })\nif destruction.hit({ id = vase, speed = 12, mass = 1 }) then\n    log.info(\"cassé !\")\nend",
);

const WEAKEN: ApiSpec = api(
    "destruction",
    "weaken",
    &[("args", "{id: EntityId, strength: number}")],
    "()",
    "Affaiblit un objet cassable (chaleur, usure) : strength est la part de résistance qui reste. Il cède seul quand sa charge devient trop lourde.",
    "local dalle = destruction.object({ kind = \"floor\", position = { 0, 3, 0 } })\ndestruction.weaken({ id = dalle, strength = 0.3 })",
);

const SOFT: ApiSpec = api(
    "destruction",
    "soft",
    &[(
        "args",
        "{id: EntityId?, name: string?, shape: string?, size: {number}?, position: {number}?, material: string?, young: number?, poisson: number?, density: number?, friction: number?, damping: number?, strength: number?, cells: number?, pinned: boolean?}",
    )],
    "EntityId",
    "Crée un objet mou (box, ball, capsule, cylinder) ou rend mou un objet existant. Il se déforme selon la rigidité réelle de sa matière, ou young (MPa).",
    "local gelee = destruction.soft({ shape = \"box\", size = { 0.6, 0.6, 0.6 }, position = { 0, 2, 0 }, young = 0.03 })\nlog.info(\"gelée\", gelee)",
);

const BENCH: ApiSpec = api(
    "destruction",
    "bench",
    &[(
        "args",
        "{id: EntityId?, of: EntityId?, name: string?, position: {number}?, yaw: number?, duration: number?, run: boolean?, progress: number?, material: string?, trial: string?, size: {number}?, notch: number?, rebar: number?, grain: number?, mass: number?, speed: number?}",
    )],
    "EntityId",
    "Pose une machine d'essai qui casse une matière, courbe en direct (trial : tension, compression, bending, impact), ou relance celle de id.",
    "local machine = destruction.bench({ material = \"pin\", trial = \"bending\", position = { 0, 0, -3 } })\ndestruction.bench({ id = machine, trial = \"impact\" })",
);

const TEST: ApiSpec = api(
    "destruction",
    "test",
    &[(
        "args",
        "{of: EntityId?, material: string?, trial: string?, size: {number}?, notch: number?, rebar: number?, grain: number?, mass: number?, speed: number?}",
    )],
    "any",
    "Essaie une matière par le calcul seul : courbe, force, contrainte et écart avec la valeur mesurée (expected).",
    "local essai = destruction.test({ material = \"chêne\", trial = \"bending\" })\nlog.info(essai.stress, \"MPa\", essai.verdict)",
);

const STATE: ApiSpec = api(
    "destruction",
    "state",
    &[("args", "{id: EntityId?}")],
    "{breakable: {any}, broken: {any}, soft: {any}, benches: {any}, breaks: {any}, problems: {any}, totals: any}",
    "Résistance des objets cassables, morceaux des objets brisés, forme des objets mous, dernières cassures.",
    "for _, objet in destruction.state({}).broken do\n    log.info(objet.id, objet.loose, \"morceaux tombés\")\nend",
);

const SETTINGS: ApiSpec = api(
    "destruction",
    "settings",
    &[(
        "args",
        "{max_debris: number?, max_pieces: number?, network_kb: number?}",
    )],
    "EntityId",
    "Limite les débris gardés, les morceaux par objet et le débit par joueur.",
    "destruction.settings({ max_debris = 400 })",
);

pub(crate) fn install(ext: &mut ScriptExtensions) {
    type Call = fn(&mut World, &ComponentRegistry, Value) -> Result<Value, String>;
    let calls: [(&ApiSpec, Call); 8] = [
        (&OBJECT, object),
        (&HIT, hit),
        (&WEAKEN, weaken),
        (&SOFT, soft),
        (&BENCH, bench),
        (&TEST, test),
        (&STATE, state),
        (&SETTINGS, settings),
    ];
    for (spec, f) in calls {
        // Les noms et les types sont constants, vérifiés par les tests.
        let _ = ext.add_described(ApiFunction::from(spec), Arc::new(f));
    }
}
