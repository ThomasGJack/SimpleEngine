//! Phase 11 : une IA crée, écrit et recharge une ressource uniquement par les outils MCP.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_resources::{ResourceManager, Side};
use se_script::{ScriptHost, register_script_component, run_scripts};
use serde_json::{Value, json};

struct Rig {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Rig {
    fn call(&mut self, tool: &str, args: Value) -> Result<String, String> {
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
                .into_iter()
                .filter_map(|c| match c {
                    ToolContent::Text(t) => Some(t),
                    ToolContent::Json(v) => Some(v.to_string()),
                    ToolContent::Png(_) => None,
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
    }
}

fn mover(speed: u32) -> String {
    format!(
        r#"--!strict
function on_tick(dt: number)
    for _, id in world.query("Name", "Transform") do
        if entity.get(id, "Name") == "porte" then
            local t = entity.get(id, "Transform")
            t.translation[1] += {speed} * dt
            entity.set(id, "Transform", t)
        end
    end
end
"#
    )
}

#[test]
fn ai_drives_resources_through_mcp() {
    let base = std::env::temp_dir().join(format!("se_mcp_resources_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let root = base.join("resources");
    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    let manager = ResourceManager::scan(&root, Side::Local).unwrap();
    let mut host = ScriptHost::new(root.clone(), engine.registry.clone()).unwrap();
    manager.install_filter(&mut host);
    engine.world.insert_non_send(host);
    engine.world.insert_non_send(manager);
    engine.add_fixed_systems(run_scripts);
    let mut rig = Rig {
        engine,
        history: CommandHistory::default(),
        run: RunState { paused: true },
        log: McpLog::default(),
        assets: base.clone(),
    };

    let out = rig
        .call(
            "create_resource",
            json!({ "name": "porte", "server_scripts": ["server/main.luau"] }),
        )
        .unwrap();
    assert!(out.contains("créée"), "{out}");
    // Ressource arrêtée : le script est écrit mais pas encore chargé.
    let out = rig
        .call(
            "write_script",
            json!({ "path": "porte/server/main.luau", "source": mover(1) }),
        )
        .unwrap();
    assert!(out.contains("pas encore chargé"), "{out}");
    let out = rig
        .call("restart_resource", json!({ "name": "porte" }))
        .unwrap();
    assert!(out.contains("démarrée"), "{out}");
    let created = rig
        .call(
            "create_entity",
            json!({ "components": { "Name": "porte", "Transform": { "translation": [0, 0] } } }),
        )
        .unwrap();
    assert!(
        created.contains("\"id\":1") || created.contains("\"id\": 1"),
        "{created}"
    );
    rig.call("step", json!({ "n": 20 })).unwrap();

    // Nouvelle version écrite par l'IA, puis rechargement à chaud.
    rig.call(
        "write_script",
        json!({ "path": "porte/server/main.luau", "source": mover(5), "confirm": true }),
    )
    .unwrap();
    let out = rig
        .call("restart_resource", json!({ "name": "porte" }))
        .unwrap();
    assert!(out.contains("redémarrée"), "{out}");
    rig.call("step", json!({ "n": 20 })).unwrap();
    let t = rig
        .call("get_component", json!({ "id": 1, "name": "Transform" }))
        .unwrap();
    // write_script recharge déjà le script : 1 m (v1) puis 5 m (v2), position conservée.
    let v: Value = serde_json::from_str(&t).unwrap();
    let x = v["translation"][0]
        .as_f64()
        .or_else(|| v["value"]["translation"][0].as_f64());
    assert!(x.is_some_and(|x| (x - 6.0).abs() < 1e-3), "{t}");

    let list = rig.call("list_resources", json!({})).unwrap();
    assert!(
        list.contains("\"started\"") && list.contains("\"restarts\": 1"),
        "{list}"
    );
    let out = rig
        .call("stop_resource", json!({ "name": "porte" }))
        .unwrap();
    assert!(out.contains("arrêtée"), "{out}");
    let err = rig
        .call("restart_resource", json!({ "name": "inconnue" }))
        .unwrap_err();
    assert!(err.contains("ressources existantes : porte"), "{err}");
}
