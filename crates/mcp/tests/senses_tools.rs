//! Phase 138, critère de validation refait uniquement par MCP : un garde entend un pas,
//! cherche, perd le joueur caché derrière un mur, puis abandonne.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_command::CommandHistory;
use se_core::Engine;
use se_gameplay::GameplayConfig;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

struct Rig {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Rig {
    fn new() -> Self {
        let assets = std::env::temp_dir().join(format!("se_senses_{}", std::process::id()));
        std::fs::create_dir_all(&assets).unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        se_script::register_script_component(&mut engine.registry).unwrap();
        se_physics::install_physics3d(&mut engine, se_physics::Physics3dConfig::default()).unwrap();
        se_nav::install_nav(&mut engine).unwrap();
        se_gameplay::install(&mut engine, GameplayConfig::new(assets.join("resources"))).unwrap();
        se_senses::install(&mut engine).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            assets,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let (request, mut rx) = McpRequest::new("ia", tool, args);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.assets,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.try_recv().unwrap().map(|content| {
            content
                .into_iter()
                .find_map(|c| match c {
                    ToolContent::Text(t) => serde_json::from_str(&t).ok(),
                    ToolContent::Json(v) => Some(v),
                    ToolContent::Png(_) => None,
                })
                .unwrap_or(Value::Null)
        })
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
    }

    fn block(&mut self, center: [f32; 3], half: [f32; 3]) -> u64 {
        let out = self.ok(
            "create_entity",
            json!({ "components": {
                "Name": "mur",
                "Transform3d": { "translation": center },
                "Collider3d": { "shape": { "box": { "half_extents": half } } }
            } }),
        );
        out["id"].as_u64().unwrap()
    }

    /// Le joueur marche en ligne droite jusqu'à `to`, à `speed` m/s, par MCP.
    fn walk(&mut self, player: u64, from: [f32; 2], to: [f32; 2], speed: f32) {
        let d = [to[0] - from[0], to[1] - from[1]];
        let length = d[0].hypot(d[1]);
        let steps = (length / (speed * 0.05)).ceil();
        let mut k = 0.0;
        while k < steps {
            k += 1.0;
            let t = k / steps;
            let p = [from[0] + d[0] * t, 0.0, from[1] + d[1] * t];
            self.ok(
                "set_component",
                json!({ "id": player, "name": "Transform3d", "value": { "translation": p } }),
            );
            self.ok("step", json!({ "n": 1 }));
        }
    }

    fn mood(&mut self, guard: u64) -> String {
        let out = self.ok("senses_get", json!({ "id": guard }));
        out["mood"].as_str().unwrap().to_owned()
    }

    /// Avance jusqu'à cette humeur ; renvoie toutes celles traversées.
    fn until(&mut self, guard: u64, mood: &str, ticks: u32) {
        for _ in 0..ticks / 5 {
            if self.mood(guard) == mood {
                return;
            }
            self.ok("step", json!({ "n": 5 }));
        }
        let state = self.ok("senses_get", json!({ "id": guard }));
        panic!("pas « {mood} » après {ticks} ticks : {state}");
    }
}

#[test]
fn ai_stages_the_guard_scene_with_tools_only() {
    let mut rig = Rig::new();
    rig.block([0.0, -0.5, 0.0], [40.0, 0.5, 40.0]);
    let long = rig.block([0.0, 1.5, 0.0], [12.0, 1.5, 0.2]);
    rig.block([9.0, 1.5, -9.0], [0.2, 1.5, 6.0]);
    rig.block([-2.0, 1.5, -9.0], [0.2, 1.5, 6.0]);
    let player = rig.ok(
        "create_entity",
        json!({ "components": {
            "Name": "Joueur", "Player": { "name": "Ana" },
            "Transform3d": { "translation": [8, 0, 4] }
        } }),
    )["id"]
        .as_u64()
        .unwrap();
    rig.ok("nav_build", json!({ "min": [-38, -38], "max": [38, 38] }));
    let made = rig.ok(
        "senses_guard_create",
        json!({ "position": [0, 0, 10], "yaw": 180 }),
    );
    assert_eq!(made["warnings"], json!([]), "{made}");
    let guard = made["id"].as_u64().unwrap();
    rig.ok("step", json!({ "n": 40 }));
    assert_eq!(rig.mood(guard), "calm");
    // Pourquoi ne le voit-il pas ? Parce qu'il lui tourne le dos.
    let probe = rig.ok("senses_probe", json!({ "id": guard, "target": player }));
    assert_eq!(probe["sees"], json!(false));
    assert!(
        probe["sight"]["why"]
            .as_str()
            .unwrap()
            .contains("champ de vision"),
        "{probe}"
    );
    // Un pas : il entend, vient voir, et voit.
    rig.walk(player, [8.0, 4.0], [7.2, 4.4], 1.4);
    rig.until(guard, "curious", 10);
    let heard = rig.ok("senses_get", json!({ "id": guard }));
    assert_eq!(heard["percepts"][0]["kind"], json!("step"), "{heard}");
    rig.until(guard, "alert", 200);
    // Le joueur, en chaussettes, file derrière le mur et disparaît.
    rig.ok(
        "set_component",
        json!({ "id": player, "name": "NoiseMaker", "value": { "steps": 15 } }),
    );
    let route = [
        [7.2, 4.4],
        [13.0, 0.5],
        [12.5, -1.5],
        [-4.0, -1.5],
        [-12.5, -18.0],
        [-12.5, -30.0],
    ];
    for leg in route.windows(2) {
        rig.walk(player, leg[0], leg[1], 6.0);
    }
    rig.until(guard, "searching", 100);
    let probe = rig.ok("senses_probe", json!({ "id": guard, "target": player }));
    assert_eq!(probe["sees"], json!(false), "{probe}");
    let lost = rig.ok("senses_get", json!({ "id": guard }));
    assert!(lost["places"]["@search"].is_array(), "{lost}");
    rig.until(guard, "calm", 1200);
    rig.ok("step", json!({ "n": 1200 }));
    let end = rig.ok("senses_get", json!({ "id": guard }));
    let p = &end["position"];
    let (x, z) = (p[0].as_f64().unwrap(), p[2].as_f64().unwrap());
    assert!(x.hypot(z - 10.0) < 1.5, "rentré à son poste : {p}");

    // Un cri derrière le mur : qui l'entend, et pourquoi si peu.
    rig.ok(
        "set_component",
        json!({ "id": player, "name": "Transform3d", "value": { "translation": [0, 0, -6] } }),
    );
    rig.ok("step", json!({ "n": 1 }));
    let probe = rig.ok("senses_probe", json!({ "id": guard, "target": player }));
    assert_eq!(probe["sight"]["blocker"], Value::Null, "{probe}");
    rig.ok(
        "senses_set",
        json!({ "id": guard, "angle": 360, "acuity": 5 }),
    );
    let probe = rig.ok("senses_probe", json!({ "id": guard, "target": player }));
    assert_eq!(probe["sight"]["blocker"]["id"], json!(long), "{probe}");
    let cry = rig.ok(
        "senses_noise",
        json!({ "id": player, "loudness": 85, "kind": "cri" }),
    );
    assert_eq!(cry["heard_by"], json!(1), "{cry}");
    assert_eq!(cry["listeners"][0]["through_walls"], json!(true));
    rig.ok("step", json!({ "n": 1 }));
    assert_eq!(rig.mood(guard), "curious");
    let all = rig.ok("senses_get", json!({}));
    assert_eq!((&all["total"], &all["wary"]), (&json!(1), &json!(1)));
    assert_eq!(all["recent_noises"][0]["kind"], json!("cri"));
}

#[test]
fn senses_tools_undo_and_explain_mistakes() {
    let mut rig = Rig::new();
    let id = rig.ok(
        "create_entity",
        json!({ "components": { "Name": "chien", "Transform3d": { "translation": [0, 0, 0] } } }),
    )["id"]
        .as_u64()
        .unwrap();
    let e = rig
        .call("senses_probe", json!({ "id": id, "target": id }))
        .unwrap_err();
    assert!(e.contains("senses_set"), "{e}");
    rig.ok(
        "senses_set",
        json!({ "id": id, "range": 10, "acuity": 10, "patrol": [[1, 0, 2], [5, 0, 2]] }),
    );
    let got = rig.ok("senses_get", json!({ "id": id }));
    assert_eq!(got["senses"]["sight"]["range"], json!(10.0));
    assert_eq!(got["places"]["@patrol"], json!([1.0, 0.0, 2.0]));
    for (args, word) in [
        (json!({ "id": id, "detects": ["Dragon"] }), "Player"),
        (json!({ "id": id, "angle": 720 }), "360"),
        (json!({ "id": 999 }), "999"),
    ] {
        let e = rig.call("senses_set", args).unwrap_err();
        assert!(e.contains(word), "{e}");
    }
    rig.ok("undo", json!({}));
    assert!(rig.call("senses_get", json!({ "id": id })).is_err());
    // Un garde se crée en un appel et s'annule en un undo.
    let e = rig
        .call(
            "senses_guard_create",
            json!({ "position": [0, 0, 0], "brain": "dragon" }),
        )
        .unwrap_err();
    assert!(e.contains("sentinelle"), "{e}");
    let made = rig.ok("senses_guard_create", json!({ "position": [2, 0, 3] }));
    assert_eq!(made["warnings"].as_array().unwrap().len(), 2, "{made}");
    assert_eq!(rig.ok("senses_get", json!({}))["total"], json!(1));
    rig.ok("undo", json!({}));
    assert_eq!(rig.ok("senses_get", json!({}))["total"], json!(0));
}
