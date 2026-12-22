//! Validation phase 56 (partie automatisable) : l'IA crée par MCP un HUD complet (barres liées à
//! l'ECS, barre d'objets, argent, pause) et le vérifie à la manette (`ui_input`), sans toucher au
//! code ; undo retire l'écran écrit.

#![allow(clippy::unwrap_used)]

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_ui::{Font, Theme, UiFlow};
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
        let assets = std::env::temp_dir().join(format!("se_ui_mcp_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(assets.join("ui")).unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        let font = Font::from_file(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts/Manrope.ttf"),
        )
        .unwrap();
        let flow = UiFlow::new(assets.join("ui"), font, Theme::forge_doux()).unwrap();
        engine.world.insert_non_send(flow);
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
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
                .iter()
                .find_map(|c| match c {
                    ToolContent::Text(t) => serde_json::from_str(t).ok(),
                    _ => None,
                })
                .unwrap_or(Value::Null)
        })
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
    }
}

fn hud() -> Value {
    let bar = |id: &str, color: &str| {
        json!({"type": "panel", "direction": "row", "align": "center", "gap": 8, "children": [
            {"type": "text", "text": id, "size": 12, "color": "text_muted", "width": 60},
            {"type": "bar", "id": format!("hud_ia.{id}"), "max": 100, "width": 180, "height": 8,
             "color": color, "bind": format!("Joueur.Data.{id}")}
        ]})
    };
    json!({
        "version": 1, "name": "hud_ia", "back": "open:pause_ia", "focus": "hud_ia.slot.0",
        "root": {"type": "panel", "children": [
            {"type": "panel", "absolute": true, "left": 20, "top": 20, "padding": 16, "gap": 8,
             "background": "panel", "radius": 16, "border": "border", "children": [
                {"type": "text", "text": "Thomas G.", "size": 16},
                bar("vie", "error"), bar("faim", "warn"), bar("soif", "info")
            ]},
            {"type": "panel", "absolute": true, "left": 376, "bottom": 20, "padding": 6,
             "background": "panel", "radius": 12, "children": [
                {"type": "slots", "id": "hud_ia.slot", "count": 9, "columns": 9, "size": 52, "gap": 6,
                 "items": [["épée", 1, "#c9ccd4"], ["pomme", 12, "#d94a3a"]]}
            ]},
            {"type": "panel", "absolute": true, "right": 20, "bottom": 16, "padding": [6, 12, 6, 12],
             "background": "panel", "radius": 8, "children": [
                {"type": "text", "id": "hud_ia.money", "text": "0 €", "size": 18, "bind": "Joueur.Data.money"}
            ]}
        ]}
    })
}

fn pause() -> Value {
    json!({
        "version": 1, "name": "pause_ia", "overlay": true, "focus": "pause_ia.resume",
        "root": {"type": "panel", "align": "center", "justify": "center", "background": "#0c0d10@0.6",
          "children": [{"type": "panel", "padding": 28, "gap": 10, "background": "panel", "radius": 16, "children": [
            {"type": "text", "text": "Pause", "size": 30},
            {"type": "button", "id": "pause_ia.resume", "text": "Reprendre", "action": "back", "variant": "primary", "width": 300},
            {"type": "setting", "text": "Musique", "control": {"type": "slider", "id": "pause_ia.music", "value": 50, "step": 10}},
            {"type": "button", "id": "pause_ia.quit", "text": "Quitter", "action": "quit", "variant": "danger", "width": 300}
          ]}]}
    })
}

#[test]
fn ai_builds_a_hud_and_drives_it_with_a_gamepad() {
    let mut h = Harness::new("hud");
    let tools = h
        .engine
        .world
        .get_non_send::<UiFlow>()
        .map(|f| f.screens().len());
    assert_eq!(tools, Some(0));

    // 1. L'IA écrit deux écrans (validés, annulables).
    let written = h.ok("ui_write_screen", json!({ "screen": hud() }));
    assert_eq!(written["live"], json!(true));
    assert!(h.assets.join("ui/hud_ia.seui").exists());
    h.ok("ui_write_screen", json!({ "screen": pause() }));
    // Réécrire sans confirmation est refusé, avec la marche à suivre.
    let err = h
        .call("ui_write_screen", json!({ "screen": hud() }))
        .unwrap_err();
    assert!(err.contains("confirm"), "{err}");
    // Un document invalide est expliqué.
    let err = h
        .call(
            "ui_write_screen",
            json!({ "screen": {"version": 1, "name": "x", "root": {"type": "bouton"}} }),
        )
        .unwrap_err();
    assert!(err.contains("panel, text, button"), "{err}");

    // 2. Ouverture et inventaire des widgets.
    h.ok("ui_open", json!({ "screen": "hud_ia", "mode": "reset" }));
    let list = h.ok("ui_list", json!({}));
    assert_eq!(list["stack"], json!(["hud_ia"]));
    let keys: Vec<&str> = list["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|w| w["key"].as_str())
        .collect();
    for k in [
        "hud_ia.vie",
        "hud_ia.faim",
        "hud_ia.soif",
        "hud_ia.slot.0",
        "hud_ia.slot.8",
        "hud_ia.money",
    ] {
        assert!(keys.contains(&k), "{k} absent de {keys:?}");
    }

    // 3. À la manette : droite ×2 sur la barre d'objets, B ouvre la pause par-dessus le HUD.
    let steps = h.ok("ui_input", json!({ "inputs": ["right", "right", "back"] }));
    assert_eq!(steps["steps"][1]["focus"], json!("hud_ia.slot.2"));
    assert_eq!(steps["stack"], json!(["hud_ia", "pause_ia"]));
    // Bas → curseur de musique, droite → +10, bas, A → « quit » remonte au jeu.
    let steps = h.ok(
        "ui_input",
        json!({ "inputs": ["down", "right", "down", "accept"] }),
    );
    assert_eq!(steps["steps"][0]["focus"], json!("pause_ia.music"));
    assert_eq!(
        h.ok("ui_get", json!({"key": "pause_ia.music"}))["value"],
        json!(60.0)
    );
    assert_eq!(
        steps["steps"][3]["events"][0]["action"],
        json!("quit"),
        "{steps}"
    );
    // Le jeu reçoit aussi ces événements à sa prochaine image.
    let pending = h
        .engine
        .world
        .get_non_send_mut::<UiFlow>()
        .unwrap()
        .take_events();
    assert!(
        pending
            .iter()
            .any(|e| matches!(e, se_ui::FlowEvent::Action { action, .. } if action == "quit"))
    );

    // 4. Clic et réglage directs, erreurs lisibles.
    h.ok("ui_click", json!({ "key": "pause_ia.resume" }));
    assert_eq!(h.ok("ui_list", json!({}))["stack"], json!(["hud_ia"]));
    h.ok(
        "ui_set",
        json!({ "key": "hud_ia.slot.4", "value": {"item": "truite", "qty": 3} }),
    );
    let err = h
        .call("ui_set", json!({ "key": "hud_ia.vi", "value": 3 }))
        .unwrap_err();
    assert!(err.contains("hud_ia.vie"), "{err}");

    // 5. undo : le fichier de pause disparaît (écriture annulée).
    h.ok("undo", json!({}));
    assert!(!h.assets.join("ui/pause_ia.seui").exists());
    let _ = std::fs::remove_dir_all(&h.assets);
}

#[test]
fn without_ui_the_tools_explain_how_to_get_one() {
    let mut h = Harness::new("none");
    h.engine.world.remove_non_send::<UiFlow>();
    let err = h.call("ui_list", json!({})).unwrap_err();
    assert!(err.contains("--ui"), "{err}");
    let _ = std::fs::remove_dir_all(&h.assets);
}

/// Demande de Thomas : un menu d'options complet s'importe en un appel, les touches viennent
/// d'`input.toml`, le préréglage de qualité règle plusieurs options, un undo retire tout.
#[test]
fn ai_imports_a_ready_made_options_menu() {
    let mut h = Harness::new("templates");
    std::fs::write(
        h.assets.join("input.toml"),
        "version = 1\n[actions]\njump = [\"Key:Space\", \"Pad:South\"]\nfish = [\"Key:KeyF\", \"Pad:West\"]\nopen_map = [\"Key:KeyM\"]\n",
    )
    .unwrap();
    let list = h.ok("ui_list_templates", json!({}));
    let names: Vec<&str> = list["templates"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(names.contains(&"options"), "{names:?}");

    // Actions inconnues : erreur qui liste celles d'input.toml.
    let err = h
        .call(
            "ui_import_template",
            json!({"template": "options", "actions": ["voler"]}),
        )
        .unwrap_err();
    assert!(err.contains("jump") && err.contains("fish"), "{err}");

    let out = h.ok("ui_import_template", json!({"template": "options"}));
    assert_eq!(out["files"].as_array().unwrap().len(), 5, "{out}");
    assert_eq!(out["missing_links"], json!([]));
    assert!(out["live"].as_bool().unwrap());
    assert!(h.assets.join("ui/options.graphics.seui").exists());

    // Écran des contrôles : une ligne par action, touche et bouton lisibles.
    h.ok(
        "ui_open",
        json!({"screen": "options.controls", "mode": "reset"}),
    );
    let jump = h.ok("ui_get", json!({"key": "options.controls.key.jump"}));
    assert_eq!(jump["value"], "Espace", "{jump}");
    let fish = h.ok("ui_get", json!({"key": "options.controls.key.fish"}));
    assert_eq!(fish["value"], "F", "{fish}");
    assert!(
        h.call("ui_get", json!({"key": "options.controls.key.forward"}))
            .is_err()
    );

    // Préréglage de qualité : « Ultra » règle la distance d'affichage.
    h.ok(
        "ui_open",
        json!({"screen": "options.graphics", "mode": "reset"}),
    );
    h.ok(
        "ui_set",
        json!({"key": "options.graphics.preset", "value": "Ultra"}),
    );
    let view = h.ok("ui_get", json!({"key": "options.graphics.view"}));
    assert_eq!(view["value"], json!(1000.0), "{view}");

    // Réimporter demande confirmation ; un undo retire les 4 écrans d'un coup.
    let err = h
        .call("ui_import_template", json!({"template": "options.audio"}))
        .unwrap_err();
    assert!(err.contains("confirm"), "{err}");
    h.ok("undo", json!({}));
    assert!(!h.assets.join("ui/options.graphics.seui").exists());
    assert!(!h.assets.join("ui/options.controls.seui").exists());
}

#[test]
fn theme_transition_and_map_by_mcp() {
    let mut h = Harness::new("vivante");
    // Thème : base et accent, puis annulation.
    let out = h.ok(
        "ui_set_theme",
        json!({ "base": "midnight", "colors": { "accent": "#4fd1c5" } }),
    );
    assert_eq!(out["low_contrast"], json!([]), "{out}");
    let accent = |h: &Harness| {
        h.engine
            .world
            .get_non_send::<UiFlow>()
            .unwrap()
            .theme()
            .accent
    };
    assert_eq!(accent(&h), se_ui::hex(0x4f_d1_c5, 1.0));
    let out = h.ok(
        "ui_set_theme",
        json!({ "colors": { "text": "#202020" }, "panel_radius": 4 }),
    );
    assert!(!out["low_contrast"].as_array().unwrap().is_empty());
    assert_eq!(out["theme"]["base"], "midnight");
    let err = h
        .call("ui_set_theme", json!({ "base": "rose" }))
        .unwrap_err();
    assert!(err.contains("parchment"), "{err}");
    let err = h
        .call("ui_set_theme", json!({ "colors": { "fond": "#000000" } }))
        .unwrap_err();
    assert!(err.contains("accent"), "{err}");
    h.ok("undo", json!({}));
    h.ok("undo", json!({}));
    assert!(!h.assets.join("ui/theme.toml").exists());

    // Minimap sans rien d'autre : l'écran est créé et ouvert ; rappeler l'outil la règle.
    let out = h.ok("ui_add_minimap", json!({ "full_map": true }));
    assert_eq!(out["created_screen"], true);
    assert!(h.assets.join("ui/carte.seui").exists());
    let list = h.ok("ui_list", json!({}));
    assert_eq!(list["stack"], json!(["hud"]));
    h.ok(
        "ui_add_minimap",
        json!({ "corner": "bottom_left", "range": 120, "rotate": false }),
    );
    let doc = h.ok("ui_get_screen", json!({ "screen": "hud" }));
    let maps = doc["root"]["children"].as_array().unwrap();
    assert_eq!(maps.len(), 1, "{doc}");
    assert_eq!(maps[0]["value"], 120.0);
    assert!(maps[0].get("top").is_none() && maps[0]["left"] == 20);
    let err = h
        .call("ui_add_minimap", json!({ "follow": "Personne" }))
        .unwrap_err();
    assert!(err.contains("Personne"), "{err}");

    h.ok(
        "ui_set_transition",
        json!({ "screen": "hud", "kind": "slide_up", "seconds": 0.3 }),
    );
    let doc = h.ok("ui_get_screen", json!({ "screen": "hud" }));
    assert_eq!(doc["transition"]["kind"], "slide_up");

    // Repère et panneau : entités ordinaires, annulables.
    let shop = h.ok(
        "create_entity",
        json!({ "components": { "Name": "Boulangerie", "Transform3d": { "translation": [4, 0, 2] } } }),
    );
    let id = shop["id"].clone();
    let out = h.ok(
        "add_map_marker",
        json!({ "id": id, "label": "Boulangerie", "color": "#ff0000", "category": "shops" }),
    );
    assert_eq!(out["marker"]["color"], json!([1.0, 0.0, 0.0, 1.0]));
    // Un second appel ne change que ce qu'il donne.
    let out = h.ok("add_map_marker", json!({ "id": id, "edge": true }));
    assert_eq!(out["marker"]["label"], "Boulangerie");
    let panel = h.ok(
        "add_world_panel",
        json!({ "text": "Ouvert", "on": id, "above": 3 }),
    );
    assert_eq!(panel["panel"]["billboard"], true);
    assert!(h.assets.join("ui/panneau_1.seui").exists());
    h.ok("undo", json!({}));
    assert!(!h.assets.join("ui/panneau_1.seui").exists());
    let err = h
        .call("add_world_panel", json!({ "text": "?" }))
        .unwrap_err();
    assert!(err.contains("position"), "{err}");
    let err = h
        .call(
            "add_world_panel",
            json!({ "screen": "absent", "position": [0, 1, 0] }),
        )
        .unwrap_err();
    assert!(err.contains("carte"), "{err}");

    // Accessibilité et sous-titres.
    h.ok(
        "set_accessibility",
        json!({ "values": { "high_contrast": true } }),
    );
    let live = h
        .engine
        .world
        .get_resource::<se_ui::AccessibilitySettings>()
        .unwrap();
    assert!(live.high_contrast);
    h.ok("undo", json!({}));
    assert!(!h.assets.join("accessibility.toml").exists());
    h.ok(
        "show_subtitle",
        json!({ "text": "Le port est fermé.", "speaker": "Ana" }),
    );
    let subtitles = h.engine.world.get_resource::<se_ui::Subtitles>().unwrap();
    assert_eq!(
        subtitles
            .visible(&se_ui::AccessibilitySettings::default())
            .len(),
        1
    );
}
