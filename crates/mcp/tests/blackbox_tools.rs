//! Boîte noire par MCP (phase 228) : une partie ralentit quand la mémoire est pleine, l'IA le lit
//! dans le rapport, retrouve l'instant et ce qui remplit la mémoire.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::time::Duration;

use se_command::CommandHistory;
use se_core::Engine;
use se_debug::blackbox::{Activity, Facts, Holder, Metric, Values};
use se_debug::{BlackBox, ProfilerHandle};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

/// Dossier de projet vide.
fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("se_blackbox_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

struct Game {
    engine: Engine,
    history: CommandHistory,
    assets: std::path::PathBuf,
}

impl Game {
    fn new(dir: &Path) -> Self {
        let assets = dir.join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            assets,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let (request, rx) = McpRequest::new("test", tool, args);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut RunState::default(),
            log: &mut McpLog::default(),
            assets_root: &self.assets,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        let content = rx.blocking_recv().unwrap()?;
        Ok(match content.into_iter().next() {
            Some(ToolContent::Json(v)) => v,
            Some(ToolContent::Text(t)) => serde_json::from_str(&t).unwrap_or(Value::String(t)),
            _ => Value::Null,
        })
    }

    /// Joue `seconds` avec des images de `ms` et la mémoire occupée à `ram` %.
    fn play(&mut self, seconds: f64, ms: u64, ram: f64) {
        let recorder = self.engine.world.resource::<BlackBox>().clone();
        let profiler = ProfilerHandle::default();
        profiler.lock().watch(true);
        let start = std::time::Instant::now();
        while start.elapsed().as_secs_f64() < seconds {
            profiler.begin_frame();
            std::thread::sleep(Duration::from_millis(ms));
            profiler.end_frame();
            let frame = profiler.lock().take_last().unwrap();
            let need = recorder.frame(&frame, 0.0, None);
            if need.facts {
                let mut values = Values::default();
                values.set(Metric::Entities, ram * 10.0);
                recorder.complete(Facts {
                    values,
                    systems: vec![("run_scripts".into(), 2.0)],
                    ram: need.memory.then(|| {
                        vec![Holder {
                            name: "modèles 3D et leurs textures".into(),
                            mb: 3.0,
                            largest: vec![("models/ville.glb".into(), 2.5)],
                        }]
                    }),
                    ..Facts::default()
                });
            }
        }
    }
}

#[test]
fn an_ai_reads_back_what_happened_while_playing() {
    let dir = folder("lecture");
    let mut game = Game::new(&dir);

    // Sans boîte noire, chaque outil dit quoi faire.
    let none = game.call("performance_report", json!({})).unwrap_err();
    assert!(none.contains("--mcp") && none.contains("run"), "{none}");
    let hardware = game.call("get_hardware", json!({})).unwrap();
    assert!(hardware["hardware"]["ram_mb"].as_f64().unwrap() > 100.0);

    let recorder = BlackBox::default();
    recorder.start(Some(se_debug::blackbox::folder_of(&game.assets)));
    game.engine.world.insert_resource(recorder.clone());
    recorder.begin(Activity::Playing, Some("scenes/ville.sescene"));
    game.play(1.6, 5, 50.0);
    game.call("performance_record", json!({ "mark": "foule ajoutée" }))
        .unwrap();
    game.play(1.6, 40, 99.0);

    let report = game.call("performance_report", json!({})).unwrap();
    assert_eq!(report["about"]["recording"], "live");
    assert_eq!(report["about"]["scene"], "scenes/ville.sescene");
    assert!(report["summary"]["fps"]["mean"].as_f64().unwrap() > 20.0);
    assert_eq!(report["longest_logic"][0]["name"], "run_scripts");
    assert!(report["events"].to_string().contains("foule ajoutée"));

    // Le passage lent seul : ses FPS sont plus bas que ceux de toute la partie.
    let slow = game
        .call("performance_report", json!({ "from": 2.2 }))
        .unwrap();
    let fps = |v: &Value| v["summary"]["fps"]["mean"].as_f64().unwrap();
    assert!(fps(&slow) < 30.0 && fps(&slow) < fps(&report), "{slow}");

    let line = game
        .call(
            "performance_timeline",
            json!({ "metrics": ["fps", "entities"], "step": 0.5 }),
        )
        .unwrap();
    assert_eq!(line["columns"], json!(["t", "fps", "entities"]));
    let rows = line["rows"].as_array().unwrap();
    assert!(rows.len() >= 5, "{line}");
    assert!(rows[0][1].as_f64().unwrap() > rows[rows.len() - 1][1].as_f64().unwrap());
    let wrong = game
        .call("performance_timeline", json!({ "metrics": ["images"] }))
        .unwrap_err();
    assert!(wrong.contains("ram_pct"), "{wrong}");
    let moment = game
        .call("performance_timeline", json!({ "at": 2.5 }))
        .unwrap();
    assert_eq!(moment["moment"]["systems"][0][0], "run_scripts");

    let memory = game
        .call("performance_memory", json!({ "programs": true }))
        .unwrap();
    let filled = memory["ram"]["filled_by"].to_string();
    assert!(filled.contains("models/ville.glb"), "{memory}");
    assert!(!memory["programs"].as_array().unwrap().is_empty());

    // La partie finie reste lisible, même par un autre moteur lancé plus tard.
    recorder.begin(Activity::Editing, None);
    recorder.flush();
    let last = game.call("performance_report", json!({})).unwrap();
    assert_eq!(last["about"]["recording"], "last");
    let only = game.call("performance_compare", json!({})).unwrap_err();
    assert!(only.contains("une seule partie"), "{only}");
    let mut later = Game::new(&dir);
    let listed = later.call("performance_recordings", json!({})).unwrap();
    let name = listed["recordings"][0]["name"].as_str().unwrap().to_owned();
    let again = later
        .call("performance_report", json!({ "recording": name }))
        .unwrap();
    assert_eq!(again["summary"]["frames"], last["summary"]["frames"]);

    // Deux parties se comparent.
    std::thread::sleep(Duration::from_millis(1100));
    recorder.begin(Activity::Playing, Some("scenes/ville.sescene"));
    game.play(1.2, 5, 50.0);
    recorder.begin(Activity::Editing, None);
    recorder.flush();
    let compared = game.call("performance_compare", json!({})).unwrap();
    assert!(
        compared["changes"].to_string().contains("\"entities\""),
        "{compared}"
    );

    game.call("performance_record", json!({ "on": false }))
        .unwrap();
    assert!(!recorder.is_on());
    let refused = game
        .call("performance_record", json!({ "mark": "x" }))
        .unwrap_err();
    assert!(refused.contains("on: true"), "{refused}");
}

#[test]
fn a_tool_that_changes_something_leaves_a_trace() {
    let dir = folder("trace");
    let mut game = Game::new(&dir);
    let recorder = BlackBox::default();
    recorder.start(None);
    game.engine.world.insert_resource(recorder.clone());
    recorder.begin(Activity::Editing, None);
    game.call("create_entity", json!({ "name": "Caisse" }))
        .unwrap();
    game.call("query_entities", json!({})).unwrap();
    let events = recorder.live().unwrap().events;
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(events[0].text.contains("create_entity"), "{events:?}");
}
