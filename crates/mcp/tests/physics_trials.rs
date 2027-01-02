//! « Vérifie la physique du moteur » (phase 179) : l'outil `physics_trials`, et les objets posés
//! par MCP sans choisir ni densité, ni frottement, ni sous-pas.

#![allow(clippy::unwrap_used)]

use std::path::Path;

use se_command::{CommandHistory, existing_ids};
use se_core::Engine;
use se_ecs::EntityId;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

struct Ai {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
}

impl Ai {
    fn new() -> Self {
        Self {
            engine: se_trials::engine(20, &Default::default()).unwrap(),
            history: CommandHistory::default(),
            run: RunState { paused: true },
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let mut log = McpLog::default();
        let (request, mut rx) = McpRequest::new("ia", tool, args);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut log,
            assets_root: Path::new("."),
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        Ok(match rx.try_recv().unwrap()?.into_iter().next() {
            Some(ToolContent::Json(v)) => v,
            Some(ToolContent::Text(t)) => serde_json::from_str(&t).unwrap_or(Value::String(t)),
            _ => Value::Null,
        })
    }

    fn create(&mut self, components: Value) -> EntityId {
        self.call("create_entity", json!({ "components": components }))
            .unwrap();
        *existing_ids(&mut self.engine.world).last().unwrap()
    }

    fn read(&mut self, id: EntityId, name: &str) -> Value {
        self.call("get_component", json!({"id": id.0, "name": name}))
            .unwrap()
    }
}

#[test]
fn the_ten_trials_are_readable_and_right() {
    let mut ai = Ai::new();
    let before = existing_ids(&mut ai.engine.world).len();
    for rate in [60, 20] {
        let answer = ai.call("physics_trials", json!({ "rate": rate })).unwrap();
        let table = answer["table"].as_str().unwrap();
        assert_eq!(answer["ok"], json!(true), "{rate} Hz\n{table}");
        assert_eq!(answer["trials"].as_array().unwrap().len(), 10);
        for trial in answer["trials"].as_array().unwrap() {
            // Chaque essai dit à quel instant il s'écarte le plus de sa référence.
            let lines = trial["lines"].as_array().unwrap();
            let dated = lines.iter().any(|l| l["gap"]["time"].is_number());
            assert!(dated, "aucun instant : {trial}");
            for line in trial["lines"].as_array().unwrap() {
                for key in ["measured", "expected", "error", "tolerance"] {
                    assert!(line.get(key).is_some(), "« {key} » absent : {line}");
                }
            }
        }
    }
    assert_eq!(existing_ids(&mut ai.engine.world).len(), before);
}

/// Les deux solveurs de la scène se comparent en un seul appel, dans la même séance.
#[test]
fn both_solvers_are_compared_in_one_call() {
    let mut ai = Ai::new();
    let both = ai
        .call("physics_trials", json!({"solver": "both", "rate": 20}))
        .unwrap();
    let solvers = both["solvers"].as_array().unwrap();
    assert_eq!(solvers.len(), 2);
    for (one, name) in solvers.iter().zip(["rapier", "simple"]) {
        assert_eq!(one["solver"], json!(name));
        assert_eq!(one["ok"], json!(true), "{name}\n{}", one["table"]);
    }
    let scene = json!({"scene": "heavy_load", "solver": "simple"});
    let load = ai.call("physics_reference", scene).unwrap();
    assert_eq!(load["solver"], json!("simple"), "{load}");
    let error = ai
        .call("physics_trials", json!({"solver": "havok"}))
        .unwrap_err();
    assert!(error.contains("rapier, simple, auto, both"), "{error}");
}

#[test]
fn one_trial_can_be_asked_and_a_mistake_is_explained() {
    let mut ai = Ai::new();
    let one = ai.call("physics_trials", json!({"trial": "02"})).unwrap();
    assert_eq!(one["trials"].as_array().unwrap().len(), 1);
    let error = ai.call("physics_trials", json!({"rate": 30})).unwrap_err();
    assert!(error.contains("60") && error.contains("20"), "{error}");
}

/// Un ballon posé sans réglage tombe comme un ballon : il pesait une centaine de fois moins, et
/// l'air l'arrêtait presque.
#[test]
fn a_ball_with_default_settings_falls_like_a_ball() {
    let mut ai = Ai::new();
    ai.create(json!({"Environment": {"wind": [0, 0], "gusts": 0}}));
    let ball = ai.create(json!({
        "Name": "ballon",
        "Transform3d": {"translation": [0, 100, 0]},
        "RigidBody3d": {},
        "Collider3d": {"shape": {"sphere": {"radius": 0.11}}}
    }));
    assert_eq!(ai.read(ball, "Collider3d")["density"], json!(100.0));
    ai.call("step", json!({"n": 40})).unwrap();
    let y = ai.read(ball, "Transform3d")["translation"][1]
        .as_f64()
        .unwrap();
    // Chute de 2 s avec Cd = 0,47 et 0,56 kg : h = v²/g · ln cosh(g t / v).
    let limit = (2.0 * 0.5575 * 9.81 / (1.204 * 0.47 * 0.038_01_f64)).sqrt();
    let fall = limit * limit / 9.81 * (9.81 * 2.0 / limit).cosh().ln();
    let gap = ((100.0 - y) / fall - 1.0).abs();
    assert!(gap < 0.03, "tombé de {:.2} m pour {fall:.2} m", 100.0 - y);
}

/// Une matière réelle donne son propre poids, et une densité choisie reste.
#[test]
fn a_real_material_or_a_chosen_density_wins_over_the_usual_one() {
    let mut ai = Ai::new();
    let shape = json!({"box": {"half_extents": [0.5, 0.5, 0.5]}});
    let steel = ai.create(json!({
        "RigidBody3d": {}, "RealMaterial": {"material": "acier"},
        "Collider3d": {"shape": shape.clone()}
    }));
    let density = ai.read(steel, "Collider3d")["density"].as_f64().unwrap();
    assert!((7_500.0..8_200.0).contains(&density), "acier : {density}");
    let chosen = ai.create(json!({
        "RigidBody3d": {}, "Collider3d": {"shape": shape, "density": 7.0}
    }));
    assert_eq!(ai.read(chosen, "Collider3d")["density"], json!(7.0));
}
