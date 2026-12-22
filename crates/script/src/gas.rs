//! API Luau `gas` (phase 156) : volumes de gaz, fuites, vérins et explosions.
//!
//! ```lua
//! local bouteille = gas.volume({kind = "tank", gas = "air", pressure = 200})
//! gas.link({from = bouteille, diameter = 0.002})
//! local bars = gas.state({id = bouteille}).volumes[1].pressure_bars
//! ```

use std::sync::Arc;

use bevy_ecs::world::World;
use se_command::EntityId;
use se_ecs::ComponentRegistry;
use se_gas::{
    Plan, blast_command, describe_point, describe_state, ignite_command, link_command,
    piston_command, volume_command,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::ScriptExtensions;
use crate::spec::{ApiFunction, ApiSpec, api};

type Answer = Result<Value, String>;

fn request<T: DeserializeOwned>(args: Value) -> Result<T, String> {
    // Une table vide arrive en liste.
    let args = if args.as_array().is_some_and(Vec::is_empty) {
        json!({})
    } else {
        args
    };
    serde_json::from_value(args).map_err(|e| e.to_string())
}

fn run<T: DeserializeOwned>(
    world: &mut World,
    registry: &ComponentRegistry,
    args: Value,
    prepare: fn(&mut World, T) -> Result<Plan, String>,
) -> Answer {
    let plan = prepare(world, request(args)?)?;
    plan.command
        .apply_forward(world, registry)
        .map_err(|e| e.to_string())?;
    Ok(json!(plan.id))
}

fn volume(world: &mut World, registry: &ComponentRegistry, args: Value) -> Answer {
    run(world, registry, args, volume_command)
}

fn link(world: &mut World, registry: &ComponentRegistry, args: Value) -> Answer {
    run(world, registry, args, link_command)
}

fn piston(world: &mut World, registry: &ComponentRegistry, args: Value) -> Answer {
    run(world, registry, args, piston_command)
}

fn ignite(world: &mut World, registry: &ComponentRegistry, args: Value) -> Answer {
    run(world, registry, args, ignite_command)
}

fn blast(world: &mut World, registry: &ComponentRegistry, args: Value) -> Answer {
    run(world, registry, args, blast_command)
}

fn state(world: &mut World, _: &ComponentRegistry, args: Value) -> Answer {
    describe_state(world, args.get("id").and_then(Value::as_u64).map(EntityId))
}

fn pressure(world: &mut World, _: &ComponentRegistry, args: Value) -> Answer {
    let point = args.get("point").cloned().unwrap_or_default();
    let point = serde_json::from_value(point)
        .map_err(|e| format!("« point » : {{x, y, z}} attendu ({e})"))?;
    describe_point(world, point)
}

const VOLUME: ApiSpec = api(
    "gas",
    "volume",
    &[(
        "args",
        "{id: EntityId?, name: string?, kind: string?, position: {number}?, size: {number}?, shape: string?, gas: string?, mix: {{gas: string, share: number?, mass: number?}}?, add: {{gas: string, share: number?, mass: number?}}?, pressure: number?, mass: number?, temperature: number?, heating: number?, insulated: boolean?, shell: {material: string?, thickness_mm: number?}?, breakable: boolean?, movable: boolean?}",
    )],
    "EntityId",
    "Crée ou règle un volume de gaz réel : kind = \"room\", \"tank\", \"balloon\" ou \"cabin\" ; pression en bars au-dessus de l'air, température en °C.",
    "local ballon = gas.volume({ kind = \"balloon\", gas = \"hélium\", position = { 0, 2, 0 } })\nlog.info(\"il s'envole\", ballon)",
);

const LINK: ApiSpec = api(
    "gas",
    "link",
    &[(
        "args",
        "{id: EntityId?, name: string?, from: EntityId?, to: EntityId?, position: {number}?, diameter: number?, length: number?, open: number?, one_way: boolean?, pump: {flow: number?, max_pressure: number?, on: boolean?}?}",
    )],
    "EntityId",
    "Relie deux volumes de gaz (trou, porte, tuyau, vanne, pompe) ; sans « to », le gaz fuit dans l'air autour.",
    "local cuve = gas.volume({ kind = \"tank\" })\nlocal vanne = gas.link({ from = cuve, diameter = 0.01, open = 0 })\ngas.link({ id = vanne, open = 1 })",
);

const PISTON: ApiSpec = api(
    "gas",
    "piston",
    &[(
        "args",
        "{id: EntityId?, name: string?, position: {number}?, direction: {number}?, diameter: number?, rod: number?, stroke: number?, chamber: EntityId?, pressure: number?, flow: number?, drive: number?}",
    )],
    "EntityId",
    "Crée un vérin et renvoie sa tige, ou la commande : drive = 1 la sort, -1 la rentre, 0 l'arrête. « flow » (L/min) en fait un vérin hydraulique.",
    "function on_start(self: EntityId)\n    local verin = gas.piston({ position = { 0, 0, 0 }, pressure = 6 })\n    timer.after(2, \"rentrer\", verin)\nend\nfunction rentrer(self: EntityId, verin: EntityId)\n    gas.piston({ id = verin, drive = -1 })\nend",
);

const IGNITE: ApiSpec = api(
    "gas",
    "ignite",
    &[("args", "{id: EntityId}")],
    "EntityId",
    "Allume une étincelle dans un volume ; erreur si le mélange ne peut pas brûler.",
    "local piece = gas.volume({ mix = { { gas = \"air\", share = 90 }, { gas = \"méthane\", share = 10 } } })\ngas.ignite({ id = piece })",
);

const BLAST: ApiSpec = api(
    "gas",
    "blast",
    &[("args", "{name: string?, position: {number}?, tnt: number?}")],
    "EntityId",
    "Fait exploser une charge (kg de TNT) : onde de choc, objets projetés, boule de feu.",
    "gas.blast({ position = { 0, 1, 0 }, tnt = 0.5 })",
);

const STATE: ApiSpec = api(
    "gas",
    "state",
    &[("args", "{id: EntityId?}")],
    "{volumes: {any}, openings: {any}, pistons: {any}, blasts: {any}, problems: {string}}",
    "Pressions, températures, débits, forces et explosions du dernier tick.",
    "for _, volume in gas.state({}).volumes do\n    log.info(volume.id, volume.pressure_bars)\nend",
);

const PRESSURE: ApiSpec = api(
    "gas",
    "pressure",
    &[("args", "{point: {number}}")],
    "{point: {number}, absolute_bars: number, temperature_celsius: number, density: number, depth: number, liquid: string?, inside: EntityId?}",
    "Pression en un point : altitude, profondeur sous l'eau ou intérieur d'un volume.",
    "local plongeur = gas.pressure({ point = { 0, -30, 0 } })\nlog.info(plongeur.absolute_bars)",
);

pub(crate) fn install(ext: &mut ScriptExtensions) {
    type Call = fn(&mut World, &ComponentRegistry, Value) -> Answer;
    let calls: [(&ApiSpec, Call); 7] = [
        (&VOLUME, volume),
        (&LINK, link),
        (&PISTON, piston),
        (&IGNITE, ignite),
        (&BLAST, blast),
        (&STATE, state),
        (&PRESSURE, pressure),
    ];
    for (spec, f) in calls {
        // Les noms et les types sont constants, vérifiés par les tests.
        let _ = ext.add_described(ApiFunction::from(spec), Arc::new(f));
    }
}
