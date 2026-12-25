//! Phase 205 par MCP : « attache la caisse à la grue avec un câble », « un pont suspendu sur le
//! ravin », puis « combien de voitures avant qu'il casse ? ».

#![allow(clippy::unwrap_used)]

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_physics::Physics3dConfig;
use serde_json::{Value, json};

struct Ai {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    dir: std::path::PathBuf,
}

impl Ai {
    fn new() -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
        se_rope::install_ropes(&mut engine);
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            dir: std::env::temp_dir().join(format!("se_rope_tools_{}", std::process::id())),
        }
    }

    fn ask(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let mut log = McpLog::default();
        let (request, mut rx) = McpRequest::new("ia", tool, args);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut log,
            assets_root: &self.dir,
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

    fn call(&mut self, tool: &str, args: Value) -> Value {
        self.ask(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"))
    }

    fn cube(&mut self, at: [f32; 3], size: [f32; 3], mass: Option<f32>) -> u64 {
        let mut c = json!({
            "Transform3d": {"translation": at, "scale": size},
            "Collider3d": {"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}},
        });
        if let Some(m) = mass {
            c["RigidBody3d"] = json!({});
            c["Collider3d"]["density"] = json!(m / size.iter().product::<f32>());
        }
        self.call("create_entity", json!({ "components": c }));
        se_command::existing_ids(&mut self.engine.world)
            .last()
            .unwrap()
            .0
    }

    fn place(&mut self, id: u64) -> [f64; 3] {
        let t = self.call("get_component", json!({"id": id, "name": "Transform3d"}));
        [0, 1, 2].map(|k| t["translation"][k].as_f64().unwrap())
    }

    fn seconds(&mut self, s: usize) {
        for _ in 0..s {
            self.call("step", json!({ "n": 20 }));
        }
    }
}

#[test]
fn tie_the_crate_to_the_crane_with_a_cable() {
    let mut ai = Ai::new();
    ai.cube([0.0, -0.5, 0.0], [60.0, 1.0, 60.0], None);
    let crane = ai.call(
        "mechanism_create",
        json!({"kind": "crane", "position": [0, 0, 0]}),
    );
    let hook = crane["hook"].as_u64().unwrap();
    let [x, y, z] = ai.place(hook);
    let load = ai.cube([x as f32, 0.5, z as f32], [1.0; 3], Some(300.0));
    // Rien d'autre que la phrase : le crochet, la caisse, un câble.
    let cable = ai.call(
        "rope_create",
        json!({"from_id": hook, "to_id": load, "kind": "steel_cable"}),
    );
    assert!(cable["holds_kg"].as_f64().unwrap() > 3000.0, "{cable}");
    let id = cable["id"].as_u64().unwrap();
    ai.call(
        "rope_set",
        json!({"id": id, "winch": -0.3, "winch_min": 1.0}),
    );
    ai.seconds(20);
    let top = ai.place(load)[1];
    assert!(top > 1.0, "la caisse n'a pas quitté le sol : {top} ({y})");
    let state = ai.call("rope_state", json!({ "id": id }));
    let pull = state["pulls_kg"].as_f64().unwrap();
    assert!((pull / 300.0 - 1.0).abs() < 0.05, "{state}");
    assert_eq!(state["broken"], json!(false));
    // Annuler enlève le câble d'un coup.
    ai.call("undo", json!({}));
    ai.call("undo", json!({}));
    assert_eq!(ai.call("rope_state", json!({}))["ropes"], json!(0));
}

/// Quatre brins entre deux moufles : le treuil ne tire qu'un quart de la tonne.
#[test]
fn four_strands_lift_a_ton_with_a_quarter_of_the_pull() {
    let mut ai = Ai::new();
    ai.cube([0.0, -0.5, 0.0], [60.0, 1.0, 60.0], None);
    let load = ai.cube([0.0, 0.5, 0.0], [1.0; 3], Some(1000.0));
    // Deux poulies en haut, deux sur la caisse.
    let mut wheels = Vec::new();
    for (x, y, on) in [
        (-0.45, 8.0, false),
        (-0.3, 1.0, true),
        (0.15, 8.0, false),
        (0.3, 1.0, true),
    ] {
        let mut c = json!({
            "Transform3d": {"translation": [x, y, 0]}, "Pulley": {"radius": 0.1, "efficiency": 1.0}
        });
        if on {
            c = json!({
                "Transform3d": {"translation": [x, y, 0]},
                "Parent": {"id": load},
                "Pulley": {"radius": 0.1, "efficiency": 1.0}
            });
        }
        ai.call("create_entity", json!({ "components": c }));
        wheels.push(
            se_command::existing_ids(&mut ai.engine.world)
                .last()
                .unwrap()
                .0,
        );
    }
    let cable = ai.call(
        "rope_create",
        json!({"from": [-3, 1, 0], "to": [0.6, 8, 0], "via": wheels, "kind": "steel_cable"}),
    );
    let id = cable["id"].as_u64().unwrap();
    ai.call("rope_set", json!({"id": id, "winch": -1.0}));
    ai.seconds(6);
    ai.call("rope_set", json!({"id": id, "winch": 0.0}));
    ai.seconds(15);
    let y = ai.place(load)[1];
    let state = ai.call("rope_state", json!({ "id": id }));
    assert!((y - 2.0).abs() < 0.2, "levée à {y} m : {state}");
    let pull = state["ends_newtons"][0].as_f64().unwrap() / 9810.0;
    assert!((pull - 0.25).abs() < 0.0125, "{pull} : {state}");
}

#[test]
fn a_bridge_over_the_ravine_and_how_many_cars_it_holds() {
    let mut ai = Ai::new();
    ai.cube([-45.0, 9.5, 0.0], [30.0, 1.0, 30.0], None);
    ai.cube([45.0, 9.5, 0.0], [30.0, 1.0, 30.0], None);
    let bridge = ai.call(
        "bridge_create",
        json!({"from": [-30, 10, 0], "to": [30, 10, 0], "kind": "footbridge", "width": 3, "cable": 0.012}),
    );
    let id = bridge["id"].as_u64().unwrap();
    let thin = json!({"from": [-30, 10, 60], "to": [30, 10, 60], "cable": 0.02});
    let e = ai.ask("bridge_create", thin).unwrap_err();
    assert!(e.contains("mm"), "{e}");
    let answer = ai.call("bridge_load", json!({}));
    assert_eq!(answer["id"], json!(id));
    println!("{answer}");
    let breaks = answer["breaks_at"].as_u64().unwrap() as usize;
    assert!((2..=20).contains(&breaks), "{answer}");
    // Les voitures se posent une à une, serrées à partir du milieu : le pont tient puis casse au
    // nombre annoncé.
    let plan = se_rope::bridge::plan(
        &serde_json::from_value(ai.call(
            "get_component",
            json!({"id": id, "name": "SuspensionBridge"}),
        ))
        .unwrap(),
    )
    .unwrap();
    let places = se_rope::bridge::queue(&plan);
    ai.seconds(2);
    for (i, [along, aside]) in places[..breaks].iter().enumerate() {
        let state = ai.call("rope_state", json!({ "id": id }));
        assert_eq!(state["fallen"], json!(false), "{i} voitures : {state}");
        let floor = 10.0 - state["dip_m"].as_f64().unwrap() as f32;
        // Elle arrive peu à peu : lâchée d'un coup, une charge tire deux fois son poids.
        let car = ai.cube(
            [*along as f32, floor + 0.51, *aside as f32],
            [4.0, 1.0, 1.8],
            Some(15.0),
        );
        for part in 1..=60 {
            let mut c = ai.call("get_component", json!({"id": car, "name": "Collider3d"}));
            c["density"] = json!(1500.0 / 7.2 * part as f32 / 60.0);
            ai.call(
                "set_component",
                json!({"id": car, "name": "Collider3d", "value": c}),
            );
            ai.call("step", json!({ "n": 4 }));
        }
        ai.seconds(3);
        let state = ai.call("rope_state", json!({ "id": id }));
        let broken = state["broken_cables"].as_u64().unwrap() > 0;
        assert_eq!(broken, i + 1 == breaks, "{} voitures : {state}", i + 1);
    }
}

#[test]
fn a_rope_wound_around_a_post_and_mistakes_explained() {
    let mut ai = Ai::new();
    let post = ai.cube([0.0, 1.0, 0.0], [0.2, 2.0, 0.2], None);
    let e = ai.ask("rope_create", json!({"to_id": post})).unwrap_err();
    assert!(e.contains("from_id"), "{e}");
    let e = ai
        .ask("rope_create", json!({"from_id": 999, "to_id": post}))
        .unwrap_err();
    assert!(e.contains("999") && e.contains(&post.to_string()), "{e}");
    let e = ai.ask("bridge_load", json!({})).unwrap_err();
    assert!(e.contains("bridge_create"), "{e}");
    let path: Vec<Value> = (0..=12)
        .map(|i| {
            let a = std::f32::consts::TAU * i as f32 / 8.0;
            json!([0.16 * a.cos(), 1.0 + 0.01 * i as f32, 0.16 * a.sin()])
        })
        .collect();
    let rope = ai.call(
        "rope_create",
        json!({"from": [2, 1, 0], "to": [-0.16, 1.12, -2], "path": path, "diameter": 0.02}),
    );
    ai.seconds(3);
    let state = ai.call("rope_state", json!({"id": rope["id"]}));
    assert!(state["touching"].as_u64().unwrap() > 2, "{state}");
}
