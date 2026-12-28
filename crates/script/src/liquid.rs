//! API Luau `liquid` (phase 153) : cuves, étendues et lecture des liquides réels.
//!
//! ```lua
//! local cuve = liquid.tank({position = {0, 0, 0}, contents = {{liquid = "eau", liters = 200}}})
//! liquid.tank({id = cuve, outlet = {open = false}})
//! local glacon = liquid.state({id = self}).bodies[1].submerged_percent
//! ```

use std::sync::Arc;

use se_command::EntityId;
use se_ecs::ComponentRegistry;
use se_ecs::world::World;
use se_liquid::{
    Plan, SpillRequest, describe_drops, describe_flows, describe_optics, describe_state,
    flow_command, gate_command, sea_command, source_command, spill_command, surface_command,
    tank_command,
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

fn flow(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = flow_command(world, request(args)?)?;
    run(world, registry, plan)
}

fn source(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = source_command(world, request(args)?)?;
    run(world, registry, plan)
}

fn gate(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = gate_command(world, request(args)?)?;
    run(world, registry, plan)
}

fn pour(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = spill_command(world, &request::<SpillRequest>(args)?)?;
    run(world, registry, plan)
}

fn sea(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = sea_command(world, request(args)?)?;
    run(world, registry, plan)
}

fn at(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let point: [f32; 3] = request(args)?;
    let found = describe_flows(world, None, &[point]);
    Ok(found["points"][0].clone())
}

fn state(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let id = args.get("id").and_then(Value::as_u64).map(EntityId);
    let mut state = describe_state(world, id);
    let flows = describe_flows(world, id, &[]);
    state["flows"] = flows["flows"].clone();
    state["worn_grounds"] = flows["worn_grounds"].clone();
    state["drops"] = describe_drops(world, id);
    Ok(state)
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
    "{tanks: {any}, flows: {any}, worn_grounds: {any}, drops: {any}, bodies: {any}, problems: {string}}",
    "Niveaux et débits des cuves, volume des étendues qui coulent, terrain creusé et déposé, gouttes en l'air, part immergée des objets, au dernier tick.",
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

const FLOW: ApiSpec = api(
    "liquid",
    "flow",
    &[(
        "args",
        "{id: EntityId?, name: string?, position: {number}?, size: {number}?, cell: number?, liquid: string?, pools: {{level: number, min: {number}, max: {number}}}?, edges: any?, ground: string?, yield_stress: number?, rain: number?, absorption: number?, erosion: number?, soil: string?, reset: boolean?}",
    )],
    "EntityId",
    "Crée ou modifie une étendue où un liquide coule sur le sol, déborde et inonde.",
    "local crue = liquid.flow({ position = { 0, 0, 0 }, size = { 60, 60 }, rain = 50, edges = \"wall\" })\nlog.info(\"étendue\", crue)",
);

const SOURCE: ApiSpec = api(
    "liquid",
    "source",
    &[(
        "args",
        "{id: EntityId?, name: string?, position: {number}?, liters_per_second: number?, radius: number?, open: boolean?, into: EntityId?, jet: {number}?, from: EntityId?, liquid: string?, celsius: number?}",
    )],
    "EntityId",
    "Crée ou modifie une source ; un débit négatif pompe, vers la cuve ou l'entité « into ».",
    "local tuyau = liquid.source({ position = { 0, 0, 0 }, liters_per_second = 20 })\nliquid.source({ id = tuyau, open = false })",
);

const GATE: ApiSpec = api(
    "liquid",
    "gate",
    &[(
        "args",
        "{id: EntityId?, name: string?, position: {number}?, yaw: number?, width: number?, height: number?, opening: number?}",
    )],
    "EntityId",
    "Crée ou modifie une vanne ; « opening » va de 0 (fermée) à 1 (levée).",
    "local vanne = liquid.gate({ position = { 0, 0, 0 }, width = 6, height = 3 })\nliquid.gate({ id = vanne, opening = 0.5 })",
);

const POUR: ApiSpec = api(
    "liquid",
    "pour",
    &[(
        "args",
        "{position: {number}, liters: number, radius: number?, liquid: string?, velocity: {number}?}",
    )],
    "EntityId",
    "Verse un seau (ou en retire, si négatif) et renvoie l'étendue qui l'a reçu.",
    "liquid.pour({ position = { 0, 0, 0 }, liters = 10 })",
);

const SEA: ApiSpec = api(
    "liquid",
    "sea",
    &[(
        "args",
        "{id: EntityId?, name: string?, position: {number}?, size: {number}?, depth: number?, wind: number?, toward: {number}?, fetch_km: number?, wind_hours: number?, swells: {{height: number, period: number, toward: {number}?}}?}",
    )],
    "EntityId",
    "Crée ou modifie une vraie mer, établie sous son vent (m/s) ; la hauteur des vagues ne se règle pas, le vent la donne.",
    "local mer = liquid.sea({ wind = 9, toward = { 1, 0 } })\nliquid.sea({ id = mer, wind = 20 })",
);

const AT: ApiSpec = api(
    "liquid",
    "at",
    &[("position", "{number}")],
    "{position: {number}, wet: boolean, surface: number?, depth: number?, velocity: {number}?}",
    "Eau en un point, vagues comprises : sous l'eau ou non, hauteur de la surface, profondeur, courant.",
    "if liquid.at({ 0, 1, 0 }).wet then\n    log.info(\"la tête est sous l'eau\")\nend",
);

pub(crate) fn install(ext: &mut ScriptExtensions) {
    type Call = fn(&mut World, &ComponentRegistry, Value) -> Result<Value, String>;
    let calls: [(&ApiSpec, Call); 10] = [
        (&TANK, tank),
        (&SURFACE, surface),
        (&STATE, state),
        (&OPTICS, optics),
        (&FLOW, flow),
        (&SOURCE, source),
        (&GATE, gate),
        (&POUR, pour),
        (&SEA, sea),
        (&AT, at),
    ];
    for (spec, f) in calls {
        // Les noms et les types sont constants, vérifiés par les tests.
        let _ = ext.add_described(ApiFunction::from(spec), Arc::new(f));
    }
}
