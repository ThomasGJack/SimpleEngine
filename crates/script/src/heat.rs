//! API Luau `heat` (phase 154) : chauffer, allumer, éteindre, mesurer.
//!
//! ```lua
//! heat.object({ id = table_id, ignite = true })
//! heat.spray({ target = table_id, liters = 30 })
//! if heat.at({ 0, 1, 0 }).danger ~= "aucun" then log.warn("trop chaud") end
//! ```

use std::sync::Arc;

use bevy_ecs::world::World;
use se_command::EntityId;
use se_ecs::ComponentRegistry;
use se_heat::{
    Plan, blackbody_report, describe_heat, describe_point, heat_command, room_command,
    spray_command,
};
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

fn object(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = heat_command(world, &request(args)?)?;
    run(world, registry, plan)
}

fn room(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = room_command(world, &request(args)?)?;
    run(world, registry, plan)
}

fn spray(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = spray_command(world, &request(args)?)?;
    run(world, registry, plan)
}

fn state(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let id = args.get("id").and_then(Value::as_u64).map(EntityId);
    Ok(describe_heat(world, id))
}

fn at(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let position: [f32; 3] = request(args)?;
    Ok(describe_point(world, position.into()))
}

fn glow(_: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    blackbody_report(request(args)?)
}

const OBJECT: ApiSpec = api(
    "heat",
    "object",
    &[(
        "args",
        "{id: EntityId, ignite: boolean?, watts: number?, celsius: number?, face: string?, insulated: boolean?, seconds: number?, start_celsius: number?, stop: boolean?}",
    )],
    "EntityId",
    "Allume, chauffe ou refroidit un objet en vraie matière ou une cuve ; renvoie son identifiant.",
    "local caisse = entity.create({ Transform3d = { translation = { 0, 1, 0 } } })\nmaterial.apply({ entity = caisse, material = \"pin\" })\nheat.object({ id = caisse, ignite = true })",
);

const ROOM: ApiSpec = api(
    "heat",
    "room",
    &[(
        "args",
        "{id: EntityId?, name: string?, position: {number}?, size: {number}?, opening: {number}?, open: boolean?}",
    )],
    "EntityId",
    "Crée ou modifie l'air d'une pièce fermée : chaleur, oxygène et fumée.",
    "local piece = heat.room({ position = { 0, 0, 0 }, size = { 4, 2.5, 4 } })\nheat.room({ id = piece, open = false })",
);

const SPRAY: ApiSpec = api(
    "heat",
    "spray",
    &[(
        "args",
        "{id: EntityId?, name: string?, target: EntityId?, position: {number}?, agent: string?, liters_per_minute: number?, radius: number?, liters: number?, on: boolean?}",
    )],
    "EntityId",
    "Verse de l'eau (\"water\") ou de la mousse (\"foam\") sur un objet ou un endroit.",
    "heat.spray({ position = { 0, 1, 0 }, radius = 2, liters = 30, agent = \"foam\" })",
);

const STATE: ApiSpec = api(
    "heat",
    "state",
    &[("args", "{id: EntityId?}")],
    "{objects: {any}, rooms: {any}, computed: number, problems: {string}}",
    "Températures en °C, flammes, combustible et résistance restants de tout ce qui est chaud.",
    "for _, objet in heat.state({}).objects do\n    log.info(objet.id, objet.celsius, objet.burning)\nend",
);

const AT: ApiSpec = api(
    "heat",
    "at",
    &[("position", "{number}")],
    "{air_celsius: number, oxygen_percent: number, smoke_g_per_m3: number, radiation_kw_per_m2: number, in_flames: boolean, danger: string}",
    "Ce que subit quelqu'un à cet endroit ; danger : \"aucun\", \"douloureux\" ou \"mortel\".",
    "local ici = heat.at({ 0, 1, 0 })\nif ici.danger ~= \"aucun\" then\n    log.warn(\"trop chaud\", ici.radiation_kw_per_m2)\nend",
);

const GLOW: ApiSpec = api(
    "heat",
    "glow",
    &[("celsius", "number")],
    "{celsius: number, color: {number}, luminance_cd_per_m2: number, visible: boolean}",
    "Couleur d'un objet chauffé à cette température (loi de Planck).",
    "local rouge = heat.glow(800).color\nlog.info(rouge[1], rouge[2], rouge[3])",
);

pub(crate) fn install(ext: &mut ScriptExtensions) {
    type Call = fn(&mut World, &ComponentRegistry, Value) -> Result<Value, String>;
    let calls: [(&ApiSpec, Call); 6] = [
        (&OBJECT, object),
        (&ROOM, room),
        (&SPRAY, spray),
        (&STATE, state),
        (&AT, at),
        (&GLOW, glow),
    ];
    for (spec, f) in calls {
        // Les noms et les types sont constants, vérifiés par les tests.
        let _ = ext.add_described(ApiFunction::from(spec), Arc::new(f));
    }
}
