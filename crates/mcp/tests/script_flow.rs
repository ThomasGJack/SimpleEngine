//! Phase 44 : l'IA écrit un script, l'explique en étapes (`explain_script`), et
//! `get_script_flow` rend le schéma avec l'étape en cours pendant l'exécution.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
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

const SCRIPT: &str = "--!strict
-- Fait monter puis redescendre une plateforme.

function on_tick(self: number, dt: number)
    local t = entity.get(self, \"Transform\")
    if t.translation[2] < 3 then
        t.translation[2] += 2 * dt
    else
        t.translation[2] = 0
    end
    entity.set(self, \"Transform\", t)
end
";

#[test]
fn ai_explains_its_script_and_the_running_step_lights_up() {
    let assets = std::env::temp_dir().join(format!("se_script_flow_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&assets);
    let scripts = assets.join("scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    let host = ScriptHost::new(&scripts, engine.registry.clone()).unwrap();
    engine.world.insert_non_send(host);
    engine.add_fixed_systems(run_scripts);
    let mut rig = Rig {
        engine,
        history: CommandHistory::default(),
        run: RunState { paused: true },
        log: McpLog::default(),
        assets,
    };

    rig.call(
        "write_script",
        json!({ "path": "plateforme.luau", "source": SCRIPT }),
    )
    .unwrap();
    // Sans explication : déroulé deviné.
    let guessed = rig
        .call("get_script_flow", json!({ "path": "plateforme.luau" }))
        .unwrap();
    assert!(guessed.contains("\"auto\": true"), "{guessed}");

    // Erreurs lisibles.
    let err = rig
        .call(
            "explain_script",
            json!({ "path": "plateforme.luau", "summary": "x", "steps": [{ "id": "a", "title": "A", "lines": [1, 99] }] }),
        )
        .unwrap_err();
    assert!(err.contains("hors du script"), "{err}");
    let err = rig
        .call(
            "explain_script",
            json!({ "path": "plateforme.luau", "summary": "x", "steps": [{ "id": "a", "title": "A", "next": ["zz"] }] }),
        )
        .unwrap_err();
    assert!(err.contains("zz"), "{err}");

    let out = rig
        .call(
            "explain_script",
            json!({
                "path": "plateforme.luau",
                "summary": "La plateforme monte de 2 m par seconde jusqu'à 3 m, puis revient en bas.",
                "steps": [
                    { "id": "lire", "kind": "start", "title": "Lire la position", "detail": "Où est la plateforme ?", "lines": [4, 5] },
                    { "id": "haut", "kind": "decision", "title": "Est-elle sous 3 m ?", "detail": "On compare sa hauteur à 3 m.", "lines": [6, 6], "next": ["monter", "bas"], "labels": ["oui", "non"] },
                    { "id": "monter", "title": "Monter", "detail": "Elle monte de 2 m par seconde.", "lines": [7, 7], "next": ["ecrire"] },
                    { "id": "bas", "title": "Revenir en bas", "detail": "Elle repart de 0 m.", "lines": [8, 9] },
                    { "id": "ecrire", "kind": "end", "title": "Enregistrer la position", "detail": "La position est écrite dans l'ECS.", "lines": [10, 11] }
                ]
            }),
        )
        .unwrap();
    assert!(out.contains("5 étape(s)"), "{out}");
    assert!(out.contains("journal IA"), "lié au write_script : {out}");
    let file = rig.assets.join("scripts/plateforme.luau.seflow");
    let flow: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(flow["version"], 1);
    assert_eq!(flow["author"]["client"], "claude-code");
    assert!(flow["author"]["script_entry"].as_u64().is_some());

    // En jeu : une plateforme qui exécute le script ; l'étape « monter » s'allume.
    rig.call("get_script_flow", json!({ "path": "plateforme.luau" }))
        .unwrap();
    rig.call(
        "create_entity",
        json!({ "components": { "Name": "plateforme", "Transform": { "translation": [0, 0] }, "Script": { "path": "plateforme.luau" } } }),
    )
    .unwrap();
    rig.call("step", json!({ "n": 3 })).unwrap();
    let running = rig
        .call("get_script_flow", json!({ "path": "plateforme.luau" }))
        .unwrap();
    let json_part: Value =
        serde_json::from_str(&running[running.find("\n{").unwrap() + 1..]).unwrap();
    let active: Vec<&str> = json_part["active"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        active.contains(&"monter"),
        "étapes actives : {active:?} ; {running}"
    );
    assert!(!active.contains(&"bas"), "{active:?}");
    assert!(running.contains("▶"), "{running}");
    assert!(json_part["journal"].as_array().unwrap().len() >= 2);

    // L'explication est annulable comme le reste.
    rig.call("undo", json!({})).unwrap(); // create_entity
    rig.call("undo", json!({})).unwrap(); // explain_script
    assert!(!file.exists());
}
