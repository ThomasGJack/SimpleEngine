//! API Luau `soil` (phases 176 et 188) : sable, neige et boue, et la force qu'ils rendent.
//!
//! ```lua
//! soil.ground({soil = "snow", size = {20, 20}})
//! local pied = soil.felt({id = joueur})
//! if pied and pied.pace < 0.7 then log.info("il peine") end
//! ```

use std::sync::Arc;
use std::time::Duration;

use se_command::EntityId;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, SoilBench, SoilTrial};
use se_grains::authoring::{Plan, describe, ground_command, shape_command};
use se_grains::bench::{Asked, BenchRequest, SoilTest, bench_command, wait};
use se_grains::describe_felt;
use serde_json::{Value, json};

use crate::ScriptExtensions;
use crate::destruction::request;
use crate::spec::{ApiFunction, ApiSpec, api};

fn run(world: &mut World, registry: &ComponentRegistry, plan: Plan) -> Result<Value, String> {
    plan.command
        .apply_forward(world, registry)
        .map_err(|e| e.to_string())?;
    Ok(json!(plan.id))
}

fn ground(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = ground_command(world, request(args)?)?;
    run(world, registry, plan)
}

fn shape(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = shape_command(world, &request(args)?)?;
    run(world, registry, plan)
}

fn state(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let id = args.get("id").and_then(Value::as_u64).map(EntityId);
    let points = args.get("points").cloned().unwrap_or(json!([]));
    Ok(describe(world, id, &request::<Vec<[f64; 3]>>(points)?))
}

fn felt(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let id = args
        .get("id")
        .and_then(Value::as_u64)
        .ok_or("« id » manquant : le personnage, l'objet ou le véhicule à mesurer")?;
    let line = describe_felt(world, Some(EntityId(id)));
    Ok(line.into_iter().next().unwrap_or(Value::Null))
}

fn bench(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let (plan, _) = bench_command(world, &request(args)?)?;
    run(world, registry, plan)
}

fn trial(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let request: BenchRequest = request(args)?;
    let mut from = SoilBench::default();
    if request.of.is_some() {
        from.trial = SoilTrial::Step;
    }
    let test = SoilTest::of(&request.bench(world, from)?)?;
    // Le calcul se fait à côté : un script n'attend jamais.
    Ok(match wait(test, Duration::ZERO) {
        Asked::Ready(recording) => recording.report(),
        Asked::Working(done) => json!({ "progress": done }),
    })
}

const GROUND: ApiSpec = api(
    "soil",
    "ground",
    &[(
        "args",
        "{id: EntityId?, name: string?, position: {number}?, size: {number}?, soil: string?, depth: number?, cell: number?, mounds: {any}?, reset: boolean?}",
    )],
    "EntityId",
    "Pose une étendue de sable, de neige ou de boue où l'on s'enfonce (soil : sand, snow, mud), ou change celle de id.",
    "local neige = soil.ground({ soil = \"snow\", size = { 20, 20 } })\nsoil.ground({ id = neige, reset = true })",
);

const SHAPE: ApiSpec = api(
    "soil",
    "shape",
    &[(
        "args",
        "{shape: string, position: {number}, soil: string?, radius: {number}?, height: number?, liters: number?, yaw: number?, leave: boolean?}",
    )],
    "EntityId",
    "Façonne un sol meuble : dune, hole (un trou) ou heap (un tas versé).",
    "soil.shape({ shape = \"dune\", position = { 0, 0, -6 } })",
);

const STATE: ApiSpec = api(
    "soil",
    "state",
    &[("args", "{id: EntityId?, points: {{number}}?}")],
    "{grounds: {any}, points: {any}, felt: {any}}",
    "Masse, relief et traces des sols meubles, surface à chaque point, et force reçue par tout ce qui les touche.",
    "local etat = soil.state({ points = { { 0, 0, 0 } } })\nlocal ici = etat.points[1]\nif ici then\n    log.info(ici.height)\nend",
);

const FELT: ApiSpec = api(
    "soil",
    "felt",
    &[("args", "{id: EntityId}")],
    "{id: EntityId, by: string, soil: string, force: number, peak_force: number?, sink: number, speed: number, pace: number?, drag: number?}?",
    "Ce que le sol meuble rend à une entité : force (N), enfoncement (m), vitesse (m/s) et part de l'allure gardée (pace). Rien si elle ne touche ni sable, ni neige, ni boue.",
    "for _, trace in soil.state({}).felt do\n    local sol = soil.felt({ id = trace.id })\n    if sol and sol.sink > 0.1 then\n        log.info(\"enfoncé\", sol.soil, sol.force)\n    end\nend",
);

const BENCH: ApiSpec = api(
    "soil",
    "bench",
    &[(
        "args",
        "{id: EntityId?, of: EntityId?, name: string?, position: {number}?, yaw: number?, trial: string?, soil: string?, load: number?, slope: number?, speed: number?, at: number?}",
    )],
    "EntityId",
    "Pose un banc où un essai se rejoue en vrais grains (trial : cylinder, step, wheel, slope), ou change celui de id.",
    "local banc = soil.bench({ trial = \"step\", soil = \"snow\", position = { 0, 0, -2 } })\nsoil.bench({ id = banc, soil = \"mud\" })",
);

const TRIAL: ApiSpec = api(
    "soil",
    "trial",
    &[(
        "args",
        "{of: EntityId?, trial: string?, soil: string?, load: number?, slope: number?}",
    )],
    "any",
    "Résultat d'un essai de sable, de neige ou de boue : forces, enfoncement, écart avec la valeur attendue. Le premier appel lance le calcul et rend progress (0 à 1) ; rappeler jusqu'à verdict.",
    "local essai = soil.trial({ trial = \"step\", soil = \"sand\", load = 80 })\nif essai.verdict then\n    log.info(essai.verdict)\nend",
);

pub(crate) fn install(ext: &mut ScriptExtensions) {
    type Call = fn(&mut World, &ComponentRegistry, Value) -> Result<Value, String>;
    let calls: [(&ApiSpec, Call); 6] = [
        (&GROUND, ground),
        (&SHAPE, shape),
        (&STATE, state),
        (&FELT, felt),
        (&BENCH, bench),
        (&TRIAL, trial),
    ];
    for (spec, f) in calls {
        // Les noms et les types sont constants, vérifiés par les tests.
        let _ = ext.add_described(ApiFunction::from(spec), Arc::new(f));
    }
}
