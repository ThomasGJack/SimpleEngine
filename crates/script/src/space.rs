//! API Luau `space` (phase 170) : vaisseaux, orbites, amarrage et passagers.
//!
//! ```lua
//! local station = space.ship({ kind = "station", orbit = { altitude = 400000, ahead = 40 } })
//! local fusee = space.ship({ kind = "rocket", position = { 0, 0, 0 } })
//! space.board(self, fusee)
//! space.fly({ id = fusee, goal = "dock", target = station })
//! ```

use std::sync::Arc;

use bevy_ecs::world::World;
use se_command::EntityId;
use se_ecs::ComponentRegistry;
use se_space::authoring::{
    BoardRequest, Plan, board_command, describe, fly_command, ship_command, system_command,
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

fn system(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = system_command(world, request(args)?)?;
    run(world, registry, plan)
}

fn ship(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = ship_command(world, request(args)?)?;
    run(world, registry, plan)
}

fn fly(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = fly_command(world, &request(args)?)?;
    run(world, registry, plan)
}

fn id_of(value: Option<&Value>) -> Result<EntityId, String> {
    value
        .and_then(Value::as_u64)
        .map(EntityId)
        .ok_or_else(|| "identifiant d'entité attendu, par exemple self".to_owned())
}

fn board(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let at = match args.get("at") {
        None | Some(Value::Null) => None,
        Some(v) => Some(request(v.clone())?),
    };
    let asked = BoardRequest {
        id: id_of(args.get("who"))?,
        ship: Some(id_of(args.get("ship"))?),
        at,
        pilot: None,
    };
    let plan = board_command(world, &asked)?;
    run(world, registry, plan)
}

fn leave(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let asked = BoardRequest {
        id: id_of(Some(&args))?,
        ship: None,
        at: None,
        pilot: None,
    };
    let plan = board_command(world, &asked)?;
    run(world, registry, plan)
}

fn pilot(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let on = match args.get("on") {
        None | Some(Value::Null) => true,
        Some(v) => v.as_bool().ok_or("« on » : true ou false attendu")?,
    };
    let asked = BoardRequest {
        id: id_of(args.get("who"))?,
        ship: None,
        at: None,
        pilot: Some(on),
    };
    let plan = board_command(world, &asked)?;
    run(world, registry, plan)
}

fn state(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let id = id_of(Some(&args))?;
    let mut out = describe(world, Some(id))?;
    Ok(out["ships"][0].take())
}

fn aboard(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let id = id_of(Some(&args))?;
    let entity = se_command::entity_by_id(world, id).map_err(|e| e.to_string())?;
    Ok(se_space::ship_of(world, entity).map_or(Value::Null, |(_, ship)| json!(ship)))
}

const SYSTEM: ApiSpec = api(
    "space",
    "system",
    &[(
        "args",
        "{preset: string?, home: string?, latitude: number?, longitude: number?, warp: number?}",
    )],
    "EntityId",
    "Règle le ciel : \"terre\", \"terre_lune\" ou \"petite\" planète, lieu du centre du monde, temps accéléré en solo.",
    "space.system({ preset = \"terre_lune\", warp = 1 })",
);

const SHIP: ApiSpec = api(
    "space",
    "ship",
    &[(
        "args",
        "{id: EntityId?, kind: string?, name: string?, position: {number}?, orbit: {altitude: number, inclination: number?, ahead: number?}?, plan: {[string]: any}?, cabin: {[string]: any}?}",
    )],
    "EntityId",
    "Crée ou modifie un vaisseau : \"rocket\", \"shuttle\" (pilotage facile), \"lander\" ou \"station\", au sol ou en orbite.",
    "local fusee = space.ship({ kind = \"rocket\", position = { 0, 0, 30 } })\nlog.info(\"fusée\", fusee)",
);

const FLY: ApiSpec = api(
    "space",
    "fly",
    &[(
        "args",
        "{id: EntityId, goal: string?, altitude: number?, target: EntityId?, at: {number}?, throttle: number?, slide: {number}?, turn: {number}?, hold: string?, heading: {number}?, separate: boolean?, keys: {string}?}",
    )],
    "EntityId",
    "Pilote un vaisseau : but de l'ordinateur de bord (\"orbit\", \"dock\", \"land\" au point de départ ou à `at`, \"undock\", \"stop\") ou commandes à la main.",
    "local fusee = space.ship({ kind = \"rocket\" })\nspace.fly({ id = fusee, goal = \"orbit\", altitude = 400000 })",
);

const BOARD: ApiSpec = api(
    "space",
    "board",
    &[
        ("who", "EntityId"),
        ("ship", "EntityId"),
        ("at", "{number}?"),
    ],
    "EntityId",
    "Fait monter une entité à bord ; elle y marche normalement, en vol aussi.",
    "function on_start(self: EntityId)\n    local navette = space.ship({ kind = \"shuttle\" })\n    space.board(self, navette)\nend",
);

const PILOT: ApiSpec = api(
    "space",
    "pilot",
    &[("who", "EntityId"), ("on", "boolean?")],
    "EntityId",
    "Donne les commandes du vaisseau à quelqu'un déjà à bord, ou les lui retire avec false. Un joueur connecté pilote alors au clavier, à la manette ou au doigt.",
    "function on_start(self: EntityId)\n    local navette = space.ship({ kind = \"shuttle\" })\n    space.board(self, navette)\n    space.pilot(self)\n    space.pilot(self, false)\nend",
);

const LEAVE: ApiSpec = api(
    "space",
    "leave",
    &[("who", "EntityId")],
    "EntityId",
    "Fait descendre une entité au pied de son vaisseau posé.",
    "function on_start(self: EntityId)\n    local navette = space.ship({ kind = \"shuttle\" })\n    space.board(self, navette)\n    space.leave(self)\nend",
);

const ABOARD: ApiSpec = api(
    "space",
    "aboard",
    &[("who", "EntityId")],
    "EntityId?",
    "Vaisseau à bord duquel se trouve une entité, ou nil.",
    "function on_start(self: EntityId)\n    local navette = space.ship({ kind = \"shuttle\" })\n    space.board(self, navette)\n    if space.aboard(self) then\n        log.info(\"à bord\")\n    end\nend",
);

const STATE: ApiSpec = api(
    "space",
    "state",
    &[("ship", "EntityId")],
    "{[string]: any}",
    "Mesures d'un vaisseau : altitude, speed, orbit, fuel, delta_v, landed, docked_to, computer, helm (pilote)…",
    "local fusee = space.ship({ kind = \"rocket\" })\nlog.info(\"altitude\", space.state(fusee).altitude)",
);

pub(crate) fn install(ext: &mut ScriptExtensions) {
    type Call = fn(&mut World, &ComponentRegistry, Value) -> Result<Value, String>;
    let calls: [(&ApiSpec, Call); 8] = [
        (&SYSTEM, system),
        (&SHIP, ship),
        (&FLY, fly),
        (&BOARD, board),
        (&PILOT, pilot),
        (&LEAVE, leave),
        (&ABOARD, aboard),
        (&STATE, state),
    ];
    for (spec, f) in calls {
        // Les noms et les types sont constants, vérifiés par les tests.
        // `board` et `pilot` reçoivent plusieurs arguments à la suite.
        let _ = if matches!(spec.name, "board" | "pilot") {
            ext.add_api(spec, Arc::new(f))
        } else {
            ext.add_described(ApiFunction::from(spec), Arc::new(f))
        };
    }
}
