//! Phase 163, critère de validation refait uniquement par MCP : une ville, un vol dont tout le
//! voisinage parle le lendemain, le marchand qui le raconte, un incendie, les relogés, une
//! scène enregistrée puis rechargée.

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
        let assets = std::env::temp_dir().join(format!("se_lives_mcp_{}", std::process::id()));
        std::fs::create_dir_all(&assets).unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        se_script::register_script_component(&mut engine.registry).unwrap();
        se_physics::install_physics3d(&mut engine, se_physics::Physics3dConfig::default()).unwrap();
        se_nav::install_nav(&mut engine).unwrap();
        se_gameplay::install(&mut engine, GameplayConfig::new(assets.join("resources"))).unwrap();
        se_senses::install(&mut engine).unwrap();
        se_brain::talk::ecs::install_talk_engine(&mut engine, &assets).unwrap();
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
}

impl Rig {
    fn steps(&mut self, mut n: u64) {
        while n > 0 {
            let k = n.min(600);
            self.ok("step", json!({ "n": k }));
            n -= k;
        }
    }

    fn service(&mut self, tool: &str, args: Value) -> Value {
        self.ok(tool, args)["result"].take()
    }

    fn until(&mut self, day: u64, hour: f64) {
        for _ in 0..2000 {
            let t = self.service("survival_time", json!({}));
            let (d, h) = (t["day"].as_u64().unwrap(), t["hour"].as_f64().unwrap());
            if d > day || (d == day && h >= hour) {
                return;
            }
            self.steps(100);
        }
        panic!("l'horloge n'avance pas");
    }
}

#[test]
fn a_town_lives_and_remembers_by_mcp_alone() {
    let mut rig = Rig::new();
    let town = rig.service("lives_town", json!({ "residents": 60, "seed": 3 }));
    assert_eq!(town["residents"], 60);
    for file in ["models/building/cube.glb", "models/kit/pnj.glb"] {
        assert!(rig.assets.join(file).is_file(), "{file} manquant");
    }
    rig.ok("nav_build", json!({}));
    rig.service(
        "survival_set_time",
        json!({ "hour": 7.5, "day_length": 600 }),
    );
    rig.until(0, 10.0);

    // Qui travaille à la bijouterie, vu par les outils seuls.
    let first = town["first_resident"].as_u64().unwrap();
    let mut staff = Vec::new();
    for id in first..first + 60 {
        let s = rig.service("lives_status", json!({ "entity": id }));
        if s["work"]["name"] == "la bijouterie" {
            staff.push((id, s));
        }
    }
    assert!(staff.len() >= 2, "{}", staff.len());
    let (merchant, status) = staff.remove(0);
    let shop = status["work"]["id"].as_u64().unwrap();
    let there = status["position"].clone();
    let thief = rig.ok(
        "create_entity",
        json!({ "components": { "Name": "Vargas", "Transform3d": { "translation": there } } }),
    )["id"]
        .as_u64()
        .unwrap();
    let theft = rig.service(
        "lives_report",
        json!({ "kind": "theft", "who": thief, "victim": merchant, "what": "un collier" }),
    );
    // Un signalement s'annule comme le reste.
    rig.ok("undo", json!({}));
    let none = rig.call("lives_who_knows", json!({ "fact": theft["fact"] }));
    assert!(none.unwrap_err().contains("inconnu"), "fait encore là");
    let theft = rig.service(
        "lives_report",
        json!({ "kind": "theft", "who": thief, "victim": merchant, "what": "un collier" }),
    );
    // Le collègue est peut-être dos tourné : dans ce cas, il l'apprend du premier témoin.
    if theft["witnesses"].as_array().unwrap().is_empty() {
        rig.service(
            "lives_tell",
            json!({ "to": staff[0].0, "fact": theft["fact"] }),
        );
    }
    rig.service(
        "lives_tell",
        json!({ "to": merchant, "fact": theft["fact"] }),
    );
    rig.until(1, 10.0);
    let known = rig.service("lives_who_knows", json!({ "fact": theft["fact"] }));
    let share = known["neighbours_aware"].as_f64().unwrap() / known["neighbours"].as_f64().unwrap();
    assert!(share >= 0.5, "{known}");
    let rep = rig.service("lives_reputation", json!({ "entity": thief }));
    assert!(rep["average"].as_f64().unwrap() < 0.0, "{rep}");
    let said = rig.ok(
        "talk_test",
        json!({ "npc": merchant, "text": "Que s'est-il passé hier ?" }),
    );
    let text = said.to_string().to_lowercase();
    assert!(
        text.contains("vargas") && text.contains("collier") && text.contains("hier"),
        "{said}"
    );

    // Incendie chez le marchand, la nuit.
    rig.service("survival_set_time", json!({ "hour": 21.5 }));
    let home = rig.service("lives_status", json!({ "entity": merchant }))["home"]["id"].clone();
    let fire = rig.service(
        "lives_alert",
        json!({ "kind": "fire", "place": home, "radius": 10 }),
    );
    rig.steps(20);
    let o = rig.service("lives_overview", json!({}));
    assert_eq!(o["alerts"].as_array().unwrap().len(), 1, "{o}");
    rig.steps(300);
    rig.service("lives_end_alert", json!({ "alert": fire["alert"] }));
    rig.steps(60);
    let s = rig.service("lives_status", json!({ "entity": merchant }));
    assert!(s["home"]["id"].is_u64() && s["home"]["id"] != home, "{s}");
    assert_eq!(s["lost_home"]["id"], home);
    assert_eq!(s["lost_home"]["state"], "burnt");
    rig.service("lives_repair", json!({ "place": home }));

    // Fichier de scène : tout revient, y compris les liens.
    rig.ok("save_scene", json!({ "path": "scenes/ville.sescene" }));
    let before = rig.service("lives_overview", json!({}));
    rig.ok("load_scene", json!({ "path": "scenes/ville.sescene" }));
    let after = rig.service("lives_overview", json!({}));
    assert_eq!(before["residents"], after["residents"]);
    assert_eq!(before["facts"], after["facts"]);
    let again = rig.service("lives_facts", json!({ "kind": "theft" }))["facts"][0].take();
    let victim = again["victim"].as_u64().unwrap();
    let v = rig.service("lives_status", json!({ "entity": victim }));
    assert_eq!(v["name"], s["name"]);
    assert_eq!(v["home"]["name"], s["home"]["name"]);
    assert_eq!(v["work"]["name"], "la bijouterie");
    assert_eq!(
        v["family"].as_array().unwrap().len(),
        s["family"].as_array().unwrap().len()
    );
    let _ = (shop, std::fs::remove_dir_all(&rig.assets));
}
