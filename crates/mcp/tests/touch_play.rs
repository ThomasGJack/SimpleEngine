//! Validation de la phase 132 par MCP : une IA joue au Pong et à une scène 3D (`examples/arene`)
//! entièrement au doigt, puis règle les commandes tactiles d'un jeu.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_script::{ScriptHost, register_script_component, run_scripts};
use serde_json::{Value, json};

/// Largeur sur hauteur de l'écran simulé par défaut.
const ASPECT: f64 = 20.0 / 9.0;

struct Rig {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Rig {
    fn new(assets: PathBuf) -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        register_script_component(&mut engine.registry).unwrap();
        let host = ScriptHost::new(assets.join("scripts"), engine.registry.clone()).unwrap();
        engine.world.insert_non_send(host);
        engine.add_fixed_systems(run_scripts);
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets,
        }
    }

    fn example(name: &str) -> Self {
        let assets =
            Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../examples/{name}/assets"));
        let mut rig = Self::new(assets);
        rig.call(
            "load_scene",
            json!({ "path": format!("scenes/{name}.sescene") }),
        );
        rig
    }

    fn try_call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let (request, mut rx) = McpRequest::new("test", tool, args);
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
                .iter()
                .rev()
                .find_map(|c| match c {
                    ToolContent::Json(v) => Some(v.clone()),
                    ToolContent::Text(t) => serde_json::from_str(t).ok(),
                    ToolContent::Png(_) => None,
                })
                .unwrap_or_default()
        })
    }

    fn call(&mut self, tool: &str, args: Value) -> Value {
        self.try_call(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"))
    }

    fn play(&mut self, args: Value) -> Value {
        let v = self.call("touch_play", args);
        let logs = v["logs"].to_string();
        assert!(!logs.to_lowercase().contains("erreur"), "{logs}");
        v
    }

    fn id(&mut self, name: &str) -> u64 {
        let v = self.call("query_entities", json!({ "name_contains": name }));
        v.as_array()
            .or_else(|| v["entities"].as_array())
            .unwrap()
            .iter()
            .find(|e| e["name"] == name)
            .unwrap()["id"]
            .as_u64()
            .unwrap()
    }

    fn component(&mut self, id: u64, component: &str) -> Value {
        self.call("get_component", json!({ "id": id, "name": component }))
    }
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("nombre attendu : {v}"))
}

#[test]
fn an_ai_plays_pong_with_two_thumbs() {
    let mut rig = Rig::example("pong");
    let ball = rig.id("balle");
    let paddles = ["raquette_gauche", "raquette_droite"].map(|n| rig.id(n));
    let mut returns = [0, 0];
    let mut before = num(&rig.component(ball, "Data")["vx"]);
    for _ in 0..300 {
        let place = rig.component(ball, "Transform")["translation"].clone();
        let fingers: Vec<Value> = [0.15, 0.85]
            .into_iter()
            .zip(paddles)
            .zip(1..)
            .map(|((x, paddle), id)| {
                let y = &rig.component(paddle, "Transform")["translation"][1];
                let gap = num(&place[1]) - num(y);
                let push = if gap.abs() < 0.4 {
                    0.0
                } else {
                    -0.1 * gap.signum()
                };
                json!({ "id": id, "at": [x, 0.5], "to": [x, 0.5 + push], "keep": true })
            })
            .collect();
        let v = rig.play(json!({ "fingers": fingers, "ticks": 2 }));
        assert_eq!(v["fingers"], json!({ "1": "stick", "2": "stick" }));
        let now = num(&rig.component(ball, "Data")["vx"]);
        if now.signum() != before.signum() && num(&place[0]).abs() > 1.0 {
            returns[usize::from(now < 0.0)] += 1;
        }
        before = now;
    }
    println!("renvois à gauche et à droite : {returns:?}");
    assert!(returns.iter().all(|n| *n >= 3), "{returns:?}");
}

/// Angles qu'il reste à tourner (droite, haut) pour viser la cible.
fn aim_error(rig: &mut Rig, me: u64, target: u64) -> [f64; 2] {
    let at = |v: Value| [0, 1, 2].map(|i| num(&v["translation"][i]));
    let from = at(rig.component(me, "Transform3d"));
    let to = at(rig.component(target, "Transform3d"));
    let look = rig.component(me, "Data");
    let [x, y, z] = [to[0] - from[0], to[1] - 1.6, to[2] - from[2]];
    let yaw = num(&look["yaw"]) - (-x).atan2(-z).to_degrees();
    let pitch = y.atan2(x.hypot(z)).to_degrees() - num(&look["pitch"]);
    [(yaw + 180.0).rem_euclid(360.0) - 180.0, pitch]
}

#[test]
fn an_ai_plays_a_3d_scene_with_fingers() {
    let mut rig = Rig::example("arene");
    let (me, target) = (rig.id("Joueur 1"), rig.id("cible 1"));
    let v = rig.play(json!({ "ticks": 1 }));
    assert_eq!(v["controls"][0]["label"], "Tir");

    // Marcher du pouce gauche.
    let v = rig.play(json!({
        "fingers": [{ "at": [0.2, 0.7], "to": [0.2, 0.5] }], "ticks": 10, "watch": me
    }));
    assert_eq!(v["fingers"]["1"], "stick");
    let walked = num(&v["before"][2]) - num(&v["after"][2]);
    assert!(walked > 1.5, "{v}");

    // Viser du pouce droit, 140° par hauteur d'écran, puis tirer d'un toucher bref.
    for _ in 0..20 {
        let [right, up] = aim_error(&mut rig, me, target);
        let part = |degrees: f64| (degrees / 140.0).clamp(-0.4, 0.4);
        let v = rig.play(json!({ "fingers": [{
            "at": [0.7, 0.45], "to": [0.7 + part(right) / ASPECT, 0.45 - part(up)]
        }]}));
        assert_eq!(v["fingers"]["1"], "look");
        if right.hypot(up) < 40.0 {
            let v = rig.play(json!({ "fingers": [{ "at": [0.7, 0.45] }] }));
            assert!(v["actions"].to_string().contains("fire"), "{v}");
        }
        if num(&rig.component(me, "Data")["score"]) > 0.0 {
            break;
        }
    }
    assert!(num(&rig.component(me, "Data")["score"]) > 0.0);

    // Le gyroscope ne vise qu'avec un doigt posé sur la zone de visée.
    let yaw = |rig: &mut Rig| num(&rig.component(me, "Data")["yaw"]);
    let start = yaw(&mut rig);
    rig.play(json!({ "gyro": [30, 0], "ticks": 10 }));
    assert!((yaw(&mut rig) - start).abs() < 1e-3);
    rig.play(json!({ "fingers": [{ "at": [0.7, 0.45] }], "gyro": [30, 0], "ticks": 10 }));
    let turned = (start - yaw(&mut rig)).rem_euclid(360.0);
    assert!((turned - 30.0).abs() < 0.2, "{turned}° au lieu de 30");

    // Le bouton Pause change les boutons affichés.
    let v = rig.play(json!({ "fingers": [{ "at": [0.94, 0.12] }] }));
    assert_eq!(v["fingers"]["1"], "Pause");
    let v = rig.play(json!({ "ticks": 1 }));
    let labels: Vec<&Value> = v["controls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| &c["label"])
        .collect();
    assert_eq!(labels, ["Pause", "Plus lent", "Plus vite"]);
}

#[test]
fn an_ai_sets_gestures_look_zone_and_gyroscope() {
    let root = std::env::temp_dir().join(format!("se_mcp_touch_play_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let assets = root.join("assets");
    std::fs::create_dir_all(assets.join("scripts")).unwrap();
    std::fs::write(
        root.join("jeu.seproj"),
        "version = 1\nname = \"Jeu\"\nstart_scene = \"a.sescene\"\n",
    )
    .unwrap();
    let mut rig = Rig::new(assets);
    let none = rig.try_call("touch_play", json!({})).unwrap_err();
    assert!(none.contains("set_touch_controls"), "{none}");

    // Un jeu fait d'un seul geste, sans aucune commande à l'écran.
    rig.call(
        "set_input_action",
        json!({ "action": "esquive", "bindings": ["Touch:SwipeLeft"] }),
    );
    let swipe = json!({ "fingers": [{ "at": [0.7, 0.5], "to": [0.4, 0.5] }], "ticks": 3 });
    let v = rig.play(swipe);
    assert_eq!(v["actions"], json!(["esquive"]));

    // Une disposition écrite par l'IA, puis un réglage seul : les commandes restent.
    rig.call(
        "set_input_action",
        json!({ "action": "regarder", "bindings": ["MouseAxis:X+"] }),
    );
    rig.call(
        "set_touch_controls",
        json!({ "controls": [{ "kind": "look", "zone": [0.5, 0, 1, 1] }] }),
    );
    let v = rig.call(
        "set_touch_controls",
        json!({ "settings": { "gyro": "on" } }),
    );
    assert_eq!(v["controls"][0]["kind"], "look");
    let v = rig.call("get_mobile_settings", json!({}));
    assert_eq!(v["touch"]["settings"]["gyro"], "on");
    let v = rig.play(json!({ "gyro": [20, 0], "ticks": 4 }));
    assert_eq!(v["actions"], json!(["regarder"]));

    let bad = rig
        .try_call(
            "set_touch_controls",
            json!({ "settings": { "gyro": "fort" } }),
        )
        .unwrap_err();
    assert!(bad.contains("touching"), "{bad}");
    let lost = rig
        .try_call("touch_play", json!({ "fingers": [{ "id": 4 }] }))
        .unwrap_err();
    assert!(lost.contains("doigt 4") && lost.contains("aucun"), "{lost}");
    std::fs::remove_dir_all(root).unwrap();
}
