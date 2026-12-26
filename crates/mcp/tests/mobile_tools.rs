//! Phase 147 : l'IA règle un jeu pour téléphone (section `[mobile]`, commandes tactiles)
//! uniquement par les outils MCP.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_command::CommandHistory;
use se_core::Engine;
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
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("se_mcp_mobile_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let assets = root.join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(
            root.join("jeu.seproj"),
            "# mon jeu\nversion = 1\nname = \"Mon jeu\"\nstart_scene = \"a.sescene\"\n\n[steam]\napp_id = 480\n",
        )
        .unwrap();
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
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
        rx.try_recv().unwrap().map(|content| match content.first() {
            Some(ToolContent::Text(t)) => serde_json::from_str(t).unwrap_or(json!(t)),
            Some(ToolContent::Json(v)) => v.clone(),
            other => panic!("réponse inattendue : {}", other.is_some()),
        })
    }

    fn project(&self) -> String {
        std::fs::read_to_string(self.assets.with_file_name("jeu.seproj")).unwrap()
    }
}

#[test]
fn mobile_section_is_written_and_undone() {
    let mut rig = Rig::new("section");
    let before = rig.project();
    let v = rig
        .call(
            "set_mobile_settings",
            json!({ "application_id": "com.studio.jeu", "orientation": "portrait" }),
        )
        .unwrap();
    assert_eq!(v["application_id"], "com.studio.jeu");
    // Un second appel ne touche que le champ donné.
    rig.call(
        "set_mobile_settings",
        json!({ "version_code": 7, "show_fps": true }),
    )
    .unwrap();
    let v = rig.call("get_mobile_settings", json!({})).unwrap();
    assert_eq!(v["orientation"], "portrait");
    assert_eq!(v["version_code"], 7);
    assert_eq!(v["show_fps"], true);
    let text = rig.project();
    assert!(
        text.starts_with("# mon jeu") && text.contains("app_id = 480"),
        "{text}"
    );

    let bad = rig
        .call("set_mobile_settings", json!({ "application_id": "jeu" }))
        .unwrap_err();
    assert!(bad.contains("application_id"), "{bad}");
    let missing = rig
        .call("set_mobile_settings", json!({ "icon": "rien.png" }))
        .unwrap_err();
    assert!(missing.contains("rien.png"), "{missing}");

    rig.call("undo", json!({})).unwrap();
    rig.call("undo", json!({})).unwrap();
    assert_eq!(rig.project(), before);
}

#[test]
fn touch_controls_come_from_the_gamepad_or_from_the_ai() {
    let mut rig = Rig::new("touch");
    let none = rig.call("set_touch_controls", json!({})).unwrap_err();
    assert!(none.contains("manette"), "{none}");
    rig.call("apply_input_preset", json!({ "preset": "platformer" }))
        .unwrap();
    let v = rig.call("get_mobile_settings", json!({})).unwrap();
    assert_eq!(v["touch"]["source"], "manette");
    rig.call("set_touch_controls", json!({})).unwrap();

    let controls =
        json!([{ "kind": "button", "at": [0.9, 0.8], "label": "Sauter", "binding": "Key:Space" }]);
    let refused = rig
        .call("set_touch_controls", json!({ "controls": controls }))
        .unwrap_err();
    assert!(refused.contains("confirm"), "{refused}");
    rig.call(
        "set_touch_controls",
        json!({ "controls": controls, "confirm": true }),
    )
    .unwrap();
    let v = rig.call("get_mobile_settings", json!({})).unwrap();
    assert_eq!(v["touch"]["source"], "touch.toml");
    assert_eq!(v["touch"]["controls"][0]["label"], "Sauter");

    let outside = json!([{ "kind": "button", "at": [1.9, 0.8], "binding": "Key:Space" }]);
    let e = rig
        .call(
            "set_touch_controls",
            json!({ "controls": outside, "confirm": true }),
        )
        .unwrap_err();
    assert!(e.contains("hors de l'écran"), "{e}");

    // Parties en ligne : un autre fichier, et rien ne change pour le jeu en solo.
    assert_eq!(v["touch"]["online"]["source"], "moteur");
    let online =
        json!([{ "kind": "button", "at": [0.9, 0.8], "label": "Agir", "binding": "Key:KeyE" }]);
    let e = rig
        .call("set_touch_controls", json!({ "online": true }))
        .unwrap_err();
    assert!(e.contains("controls"), "{e}");
    let done = rig
        .call(
            "set_touch_controls",
            json!({ "online": true, "controls": online }),
        )
        .unwrap();
    assert_eq!(done["file"], "touch_online.toml");
    let v = rig.call("get_mobile_settings", json!({})).unwrap();
    assert_eq!(v["touch"]["online"]["controls"][0]["label"], "Agir");
    assert_eq!(v["touch"]["controls"][0]["label"], "Sauter");
}
