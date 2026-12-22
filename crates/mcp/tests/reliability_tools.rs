//! Validation de la phase 111 par MCP : panique provoquée, partie rejouée à l'identique et
//! ancienne scène convertie, avec les seuls outils qu'une IA a sous la main.

#![allow(clippy::unwrap_used)]

use bevy_ecs::system::Query;
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::Transform;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_script::{ScriptHost, add_session_hooks, register_script_component, run_scripts};
use serde_json::{Value, json};

struct Harness {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: std::path::PathBuf,
}

impl Harness {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("se_reliability_mcp_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let assets = root.join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, mut rx) = McpRequest::new("claude-code", tool, args);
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
        rx.try_recv().unwrap()
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        let content = self
            .call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"));
        content
            .iter()
            .rev()
            .find_map(|c| match c {
                ToolContent::Text(t) => serde_json::from_str(t).ok(),
                _ => None,
            })
            .unwrap_or(Value::Null)
    }
}

/// Position tirée au sort à chaque tick : sans graine commune, deux parties diffèrent.
const WANDER: &str = r#"--!strict
function on_tick(self: number, dt: number)
    local t = entity.get(self, "Transform")
    t.translation[1] += math.random() - 0.4
    t.translation[2] += math.sin(t.translation[1]) * dt
    entity.set(self, "Transform", t)
end
"#;

fn drift(mut q: Query<&mut Transform>) {
    for mut t in &mut q {
        t.rotation += 0.05 * t.translation.x.cos();
    }
}

fn with_scripts(h: &mut Harness) {
    let scripts = h.assets.join("scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    std::fs::write(scripts.join("balade.luau"), WANDER).unwrap();
    register_script_component(&mut h.engine.registry).unwrap();
    let host = ScriptHost::new(scripts, h.engine.registry.clone()).unwrap();
    h.engine.world.insert_non_send(host);
    add_session_hooks(&mut h.engine.world);
    h.engine.add_fixed_systems((run_scripts, drift));
}

#[test]
fn a_provoked_panic_is_reported_and_the_game_goes_on() {
    let mut h = Harness::new("panique");
    let report = h.ok("test_panic", json!({}));
    assert_eq!(report["fault"]["system"], "provoked_panic", "{report}");
    assert_eq!(report["fault"]["disabled"], true, "{report}");
    assert_eq!(report["ticks_after"], 2, "{report}");
    let list = h.ok("system_list", json!({}));
    let off: Vec<&Value> = list["systems"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["enabled"] == false)
        .collect();
    assert_eq!(off.len(), 1, "{list}");
    assert_eq!(
        h.ok("get_logs", json!({}))["faults"][0]["system"],
        "provoked_panic"
    );
    // Un nom inconnu : l'erreur donne ceux qui existent.
    let error = h
        .call("system_enable", json!({ "name": "phisics" }))
        .unwrap_err();
    assert!(error.contains("provoked_panic"), "{error}");
    // L'outil se rappelle autant de fois que voulu.
    assert_eq!(h.ok("test_panic", json!({}))["ticks_after"], 2);
}

#[test]
fn a_recorded_session_replays_with_the_same_fingerprints() {
    let mut h = Harness::new("partie");
    with_scripts(&mut h);
    for i in 0..4 {
        h.ok(
            "create_entity",
            json!({ "components": {
                "Name": format!("promeneur_{i}"),
                "Transform": { "translation": [i, 1], "rotation": 0, "scale": [1, 1] },
                "Script": { "path": "balade.luau" }
            }}),
        );
    }
    // Enregistrement en continu : une modification en cours de partie est rejouée aussi.
    h.ok("session_record", json!({}));
    h.engine.run_ticks(30);
    h.ok(
        "set_component",
        json!({ "id": 2, "name": "Transform", "value": {
            "translation": [50, 0], "rotation": 0, "scale": [1, 1]
        }}),
    );
    h.engine.run_ticks(30);
    h.ok("session_stop", json!({ "path": "tests/partie.sesession" }));
    let after = h.ok("get_component", json!({ "id": 2, "name": "Transform" }));

    let report = h.ok(
        "session_replay",
        json!({ "path": "tests/partie.sesession" }),
    );
    assert_eq!(report["identical"], true, "{report}");
    assert_eq!(report["ticks"], 60, "{report}");
    // Le monde d'avant la relecture est remis.
    assert_eq!(
        h.ok("get_component", json!({ "id": 2, "name": "Transform" })),
        after
    );

    // Un script modifié : l'écart est daté et nommé.
    std::fs::write(
        h.assets.join("scripts/balade.luau"),
        WANDER.replace("0.4", "0.41"),
    )
    .unwrap();
    let scripts = h.assets.join("scripts");
    let host = ScriptHost::new(scripts, h.engine.registry.clone()).unwrap();
    h.engine.world.insert_non_send(host);
    let report = h.ok(
        "session_replay",
        json!({ "path": "tests/partie.sesession" }),
    );
    assert_eq!(report["identical"], false, "{report}");
    assert_eq!(report["divergence"]["index"], 0, "{report}");
    assert_eq!(report["divergence"]["components"], json!(["Transform"]));
}

#[test]
fn an_old_scene_opens_and_upgrades_and_the_upgrade_is_undoable() {
    let mut h = Harness::new("ancienne");
    let old = json!({ "version": 1, "entities": [
        { "components": { "Name": "coffre",
          "Transform": { "translation": [3, 4], "rotation": 0, "scale": [1, 1] } } }
    ]})
    .to_string();
    std::fs::create_dir_all(h.assets.join("scenes")).unwrap();
    let file = h.assets.join("scenes/vieille.sescene");
    std::fs::write(&file, &old).unwrap();
    h.ok(
        "load_scene",
        json!({ "path": "scenes/vieille.sescene", "confirm": true }),
    );
    let found = h.ok("query_entities", json!({})).to_string();
    assert!(found.contains("coffre"), "{found}");

    let plan = h.ok("upgrade_files", json!({ "dry_run": true }));
    assert_eq!(plan["files"][0]["from"], 1, "{plan}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), old);
    h.ok("upgrade_files", json!({}));
    let new: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(new["version"], se_core::SCENE_VERSION);
    assert!(
        h.ok("upgrade_files", json!({}))["files"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    h.ok("undo", json!({}));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), old);
}

#[test]
fn the_tick_gives_the_same_state_with_one_or_all_threads() {
    let mut h = Harness::new("fils");
    with_scripts(&mut h);
    for i in 0..6 {
        h.ok(
            "create_entity",
            json!({ "components": {
                "Transform": { "translation": [i, 0.0], "rotation": 0.0, "scale": [1.0, 1.0] },
                "Script": { "path": "balade.luau" }
            }}),
        );
    }
    let before = h.engine.tick_count();
    let report = h.ok(
        "tick_threads",
        json!({ "systems": "always", "check_ticks": 40 }),
    );
    assert_eq!(report["check"]["identical"], true, "{report}");
    assert_eq!(report["check"]["ticks"], 40, "{report}");
    assert_eq!(report["systems"], "always", "{report}");
    // Le monde est revenu au départ.
    assert_eq!(h.engine.tick_count(), before);
    let waves = report["waves"].to_string();
    assert!(
        waves.contains("run_scripts") && waves.contains("drift"),
        "{waves}"
    );
    let error = h
        .call("tick_threads", json!({ "systems": "turbo" }))
        .unwrap_err();
    assert!(error.contains("always"), "{error}");
}
