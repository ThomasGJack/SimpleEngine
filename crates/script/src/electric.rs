//! API Luau `electric` (phase 155) : poser, brancher, couper et mesurer.
//!
//! ```lua
//! local pile = electric.device({ kind = "battery" })
//! local lampe = electric.device({ kind = "lamp", volts = 12, position = { 2, 0, 0 } })
//! electric.cable({ from = pile, to = lampe })
//! ```

use std::sync::Arc;

use bevy_ecs::world::World;
use se_command::EntityId;
use se_ecs::ComponentRegistry;
use se_electric::{
    Plan, cable_command, describe_circuit, device_command, magnet_command, strike_command,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::ScriptExtensions;
use crate::spec::{ApiFunction, ApiSpec, api};

/// Lignes rendues au plus par `electric.state`.
const MOST: usize = 1000;

fn request<T: DeserializeOwned>(args: Value) -> Result<T, String> {
    serde_json::from_value(args).map_err(|e| e.to_string())
}

fn run(world: &mut World, registry: &ComponentRegistry, plan: Plan) -> Result<Value, String> {
    plan.command
        .apply_forward(world, registry)
        .map_err(|e| e.to_string())?;
    Ok(json!(plan.id))
}

fn device(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = device_command(world, &request(args)?)?;
    run(world, registry, plan)
}

fn cable(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = cable_command(world, &request(args)?)?;
    run(world, registry, plan)
}

fn magnet(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = magnet_command(world, &request(args)?)?;
    run(world, registry, plan)
}

fn strike(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = strike_command(world, &request(args)?)?;
    run(world, registry, plan)
}

fn state(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let id = args.get("id").and_then(Value::as_u64).map(EntityId);
    Ok(describe_circuit(world, id, MOST))
}

const DEVICE: ApiSpec = api(
    "electric",
    "device",
    &[(
        "args",
        "{id: EntityId?, name: string?, position: {number}?, kind: string?, sealed: boolean?, repair: boolean?, volts: number?, watts: number?, watt_hours: number?, charge: number?, rechargeable: boolean?, ohms: number?, on: boolean?, earthed: boolean?, lamp: string?, rpm: number?, load: number?, blocked: boolean?, closed: boolean?, amps: number?, differential: number?, primary: number?, secondary: number?, turns: number?, pole: number?}",
    )],
    "EntityId",
    "Crée, règle ou répare un appareil : battery, generator, lamp, motor, heater, resistor, appliance, switch, fuse, breaker, transformer, electromagnet ou socket.",
    "local bouton = electric.device({ kind = \"switch\", position = { 0, 1, 0 } })\nelectric.device({ id = bouton, closed = true })",
);

const CABLE: ApiSpec = api(
    "electric",
    "cable",
    &[(
        "args",
        "{id: EntityId?, name: string?, from: EntityId?, to: EntityId?, from_pole: string?, to_pole: string?, material: string?, section: number?, wires: number?, length: number?, path: {{number}}?, insulated: boolean?, cut: boolean?, flexible: boolean?, strands: number?, broken: number?, repair: boolean?}",
    )],
    "EntityId",
    "Relie deux appareils (deux fils : aller et retour) ou règle un câble ; section en mm².",
    "local secteur = electric.device({ kind = \"generator\" })\nlocal lampe = electric.device({ kind = \"lamp\", position = { 3, 2, 0 } })\nelectric.cable({ from = secteur, to = lampe, section = 1.5 })",
);

const MAGNET: ApiSpec = api(
    "electric",
    "magnet",
    &[(
        "args",
        "{id: EntityId?, name: string?, position: {number}?, tesla: number?, size: {number}?}",
    )],
    "EntityId",
    "Crée un aimant permanent ou aimante un objet : il tire le fer, l'acier et les autres aimants.",
    "electric.magnet({ position = { 0, 2, 0 }, tesla = 1.3 })",
);

const STRIKE: ApiSpec = api(
    "electric",
    "strike",
    &[("args", "{position: {number}, kiloamps: number?}")],
    "EntityId",
    "Fait tomber la foudre autour d'un point, sur ce qui dépasse le plus ; renvoie l'éclair.",
    "electric.strike({ position = { 10, 0, 5 } })",
);

const STATE: ApiSpec = api(
    "electric",
    "state",
    &[("args", "{id: EntityId?}")],
    "{devices: {any}, cables: {any}, faults: {any}, shocked: {any}, problems: {string}, total: any, listed: boolean, active_circuits: number, last_strike: any}",
    "Tensions, courants, puissances, températures et pannes de tous les circuits, ou d'un seul appareil.",
    "for _, panne in electric.state({}).faults do\n    log.warn(panne.id, panne.why)\nend",
);

pub(crate) fn install(ext: &mut ScriptExtensions) {
    type Call = fn(&mut World, &ComponentRegistry, Value) -> Result<Value, String>;
    let calls: [(&ApiSpec, Call); 5] = [
        (&DEVICE, device),
        (&CABLE, cable),
        (&MAGNET, magnet),
        (&STRIKE, strike),
        (&STATE, state),
    ];
    for (spec, f) in calls {
        // Les noms et les types sont constants, vérifiés par les tests.
        let _ = ext.add_described(ApiFunction::from(spec), Arc::new(f));
    }
}
