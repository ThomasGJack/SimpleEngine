//! API Luau `wear` (phase 206) : vieillir, rayer, nettoyer, salir, mesurer.
//!
//! ```lua
//! wear.age({ id = grange, text = "abandonnée depuis vingt ans" })
//! wear.clean({ id = voiture, method = "jet" })
//! ```

use std::sync::Arc;

use se_command::EntityId;
use se_ecs::ComponentRegistry;
use se_ecs::world::World;
use se_wear::request;
use serde_json::{Value, json};

use crate::ScriptExtensions;
use crate::spec::{ApiFunction, ApiSpec, api};

fn act(
    world: &mut World,
    registry: &ComponentRegistry,
    name: &str,
    args: Value,
) -> Result<Value, String> {
    let plan = request::plan(world, name, args, &|_, _| None)?;
    let out = request::outcome(&plan);
    plan.command
        .apply_forward(world, registry)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

fn age(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    act(world, registry, "age", args)
}

fn scratch(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    act(world, registry, "scratch", args)
}

fn clean(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    act(world, registry, "clean", args)
}

fn dirty(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    act(world, registry, "dirty", args)
}

fn state(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let id = args.get("id").and_then(Value::as_u64).map(EntityId);
    request::describe(world, id)
}

fn settings(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let (command, settings) = request::settings(world, args)?;
    if let Some(command) = command {
        command
            .apply_forward(world, registry)
            .map_err(|e| e.to_string())?;
    }
    Ok(json!(settings))
}

const AGE: ApiSpec = api(
    "wear",
    "age",
    &[(
        "args",
        "{id: EntityId?, ids: {EntityId}?, radius: number?, text: string?, years: number?, place: string?, shelter: string?, scratches: number?}",
    )],
    "{objects: {any}}",
    "Vieillit un objet et ce qui y est attaché ; renvoie son état avant et après.",
    "local caisse = entity.create({ Transform3d = { translation = { 0, 1, 0 } }, Model3d = { model = \"@cube\" } })\nmaterial.apply({ entity = caisse, material = \"steel\" })\nwear.age({ id = caisse, text = \"abandonnée depuis vingt ans au bord de la mer\" })",
);

const SCRATCH: ApiSpec = api(
    "wear",
    "scratch",
    &[(
        "args",
        "{id: EntityId?, ids: {EntityId}?, tool: string?, hardness_mpa: number?, force: number?, side: string?, height: number?, length: number?, from: {number}?, to: {number}?}",
    )],
    "{objects: {any}}",
    "Raye un objet avec un outil ; `mark` est absent si l'objet est trop dur.",
    "local tole = entity.create({ Transform3d = { translation = { 0, 1, 0 } }, Model3d = { model = \"@cube\" } })\nmaterial.apply({ entity = tole, material = \"aluminium\" })\nwear.scratch({ id = tole, tool = \"key\", side = \"left\" })",
);

const CLEAN: ApiSpec = api(
    "wear",
    "clean",
    &[(
        "args",
        "{id: EntityId?, ids: {EntityId}?, radius: number?, method: string?}",
    )],
    "{objects: {any}}",
    "Nettoie un objet : \"jet\", \"rain\", \"cloth\", \"sand\" ou \"paint\".",
    "local caisse = entity.create({ Transform3d = { translation = { 0, 1, 0 } }, Model3d = { model = \"@cube\" } })\nwear.clean({ id = caisse, method = \"jet\" })",
);

const DIRTY: ApiSpec = api(
    "wear",
    "dirty",
    &[(
        "args",
        "{id: EntityId?, ids: {EntityId}?, radius: number?, with: string?, amount: number?}",
    )],
    "{objects: {any}}",
    "Salit un objet de boue (\"mud\") ou de poussière (\"dust\"), en g/m².",
    "local caisse = entity.create({ Transform3d = { translation = { 0, 1, 0 } }, Model3d = { model = \"@cube\" } })\nwear.dirty({ id = caisse, with = \"mud\", amount = 300 })",
);

const STATE: ApiSpec = api(
    "wear",
    "state",
    &[("args", "{id: EntityId?}")],
    "{objects: {any}, settings: {[string]: any}, time_runs: boolean}",
    "Rouille, poussière, boue, rayures et résistance restante des objets usés.",
    "for _, objet in wear.state({}).objects do\n    log.info(objet.id, objet.wear.tarnished, objet.wear.strength)\nend",
);

const SETTINGS: ApiSpec = api(
    "wear",
    "settings",
    &[(
        "args",
        "{on: boolean?, speed: number?, place: string?, effects: boolean?}",
    )],
    "{on: boolean, speed: number, place: string, effects: boolean}",
    "Lit ou change les réglages de l'usure de toute la scène.",
    "wear.settings({ speed = 365, place = \"coast\" })",
);

pub(crate) fn install(ext: &mut ScriptExtensions) {
    type Call = fn(&mut World, &ComponentRegistry, Value) -> Result<Value, String>;
    let calls: [(&ApiSpec, Call); 6] = [
        (&AGE, age),
        (&SCRATCH, scratch),
        (&CLEAN, clean),
        (&DIRTY, dirty),
        (&STATE, state),
        (&SETTINGS, settings),
    ];
    for (spec, f) in calls {
        // Les noms et les types sont constants, vérifiés par les tests.
        let _ = ext.add_described(ApiFunction::from(spec), Arc::new(f));
    }
}
