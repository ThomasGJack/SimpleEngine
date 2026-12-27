//! Phase 203 : « remplis le stade puis déclenche l'alarme », par MCP et sans rien régler.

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
    /// Images renvoyées par le dernier appel.
    pictures: Vec<Vec<u8>>,
}

impl Rig {
    fn new(name: &str) -> Self {
        let assets =
            std::env::temp_dir().join(format!("se_evacuation_{name}_{}", std::process::id()));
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
            pictures: Vec::new(),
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
        self.pictures.clear();
        rx.try_recv().unwrap().map(|content| {
            for c in &content {
                if let ToolContent::Png(png) = c {
                    self.pictures.push(png.clone());
                }
            }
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

/// Copie les images à regarder dans `SE_CAPTURES`, si la variable est donnée.
fn keep(rig: &Rig, name: &str) {
    if let Ok(dir) = std::env::var("SE_CAPTURES") {
        for png in &rig.pictures {
            std::fs::write(format!("{dir}/{name}.png"), png).unwrap();
        }
        let gif = rig.assets.join("captures/evacuation.gif");
        if gif.is_file() {
            std::fs::copy(gif, format!("{dir}/{name}.gif")).unwrap();
        }
    }
}

#[test]
fn one_sentence_fills_the_stadium_and_empties_it() {
    let mut rig = Rig::new("stade");
    let report = rig.ok(
        "crowd_evacuate",
        json!({ "venue": "stadium", "people": 800 }),
    );
    println!("{report}");
    keep(&rig, "stade");
    assert_eq!(report["people"], 800);
    assert_eq!(report["out"], 800, "tout le monde sort");
    assert_eq!(report["inside"], 0);
    assert_eq!(
        report["hurt"], 0,
        "pressés mais pas paniqués : personne n'est blessé"
    );
    let total = report["total_s"].as_f64().unwrap();
    // 800 personnes par quatre portes de 1,2 m : au mieux 88 s à 1,9 personne par mètre et par
    // seconde, et personne ne traîne des minutes.
    assert!((80.0..220.0).contains(&total), "{total} s");
    assert_eq!(rig.pictures.len(), 1, "le plan des densités");
    assert!(report["video"]["frames"].as_u64().unwrap() > 10);
    let map = rig.ok("crowd_map", json!({ "level": "dense", "limit": 5 }));
    assert!(map["result"]["total"].as_u64().unwrap() > 0, "{map}");
}

#[test]
fn closing_an_exit_and_trying_again_takes_longer() {
    let mut rig = Rig::new("salle");
    let venue = rig.ok(
        "crowd_venue",
        json!({ "exits": 2, "width": 14, "depth": 14 }),
    );
    let open = rig.ok("crowd_evacuate", json!({ "people": 200 }));
    keep(&rig, "salle_ouverte");
    let door = venue["result"]["exits"][0].clone();
    rig.ok("crowd_exit", json!({ "exit": door, "state": "blocked" }));
    let blocked = rig.ok("crowd_evacuate", json!({ "people": 200, "refill": true }));
    keep(&rig, "salle_bloquee");
    println!("{open}\n{blocked}");
    let time = |r: &Value| r["total_s"].as_f64().unwrap();
    assert!(time(&blocked) > time(&open) * 1.3);
    assert_eq!(blocked["exits"][0]["out"], 0);
    assert_eq!(blocked["out"], 200);
}

#[test]
fn filling_is_undone_and_errors_say_what_to_do() {
    let mut rig = Rig::new("erreurs");
    let e = rig.call("crowd_alarm", json!({})).unwrap_err();
    assert!(e.contains("crowd.fill"), "{e}");
    let e = rig.call("crowd_plan", json!({})).unwrap_err();
    assert!(e.contains("crowd_venue"), "{e}");
    rig.ok("crowd_venue", json!({ "kind": "room", "exits": 3 }));
    rig.ok("crowd_fill", json!({ "count": 50, "guides": 2 }));
    assert_eq!(
        rig.ok("crowd_evacuation", json!({}))["result"]["inside"],
        50
    );
    rig.call("undo", json!({})).unwrap();
    assert_eq!(rig.ok("crowd_evacuation", json!({}))["result"]["inside"], 0);
}
