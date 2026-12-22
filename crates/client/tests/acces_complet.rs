//! Validation de la phase 165, par les outils MCP : la vérification signale un texte trop peu
//! contrasté et un flash trop rapide dans un projet piégé, puis se tait une fois le projet
//! corrigé ; l'écran se lit à voix haute, les sons se voient, les commandes s'adaptent.
//! `SE_ACCES_PNG=<dossier>` garde les captures.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use client::capture::Capturer;
use client::game_ui;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::TextureFilter;
use se_script::{ScriptHost, run_scripts};
use serde_json::{Value, json};

struct Rig {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    root: PathBuf,
    capturer: Capturer,
    png: Vec<u8>,
}

impl Rig {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("se_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["ui", "scripts", "scenes"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        let mut engine = Engine::new(20.0).unwrap();
        se_script::register_script_component(&mut engine.registry).unwrap();
        se_audio::register_audio_components(&mut engine.registry).unwrap();
        let host = ScriptHost::new(root.join("scripts"), engine.registry.clone()).unwrap();
        engine.world.insert_non_send(host);
        engine.add_fixed_systems(run_scripts);
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Linear),
            root,
            png: Vec::new(),
        }
    }

    fn open(&mut self, screen: &str) {
        let (loaded, messages) =
            game_ui::load_flow(&mut self.engine.world, &self.root, Some(screen));
        assert!(loaded, "{messages:?}");
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let (request, mut rx) = McpRequest::new("test", tool, args);
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, r: &se_mcp::ScreenshotRequest| capturer.capture(engine, r);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.root,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        let mut out = Value::Null;
        for c in rx.try_recv().unwrap()? {
            match c {
                ToolContent::Text(t) => out = serde_json::from_str(&t).unwrap_or(Value::String(t)),
                ToolContent::Json(v) => out = v,
                ToolContent::Png(p) => self.png = p,
            }
        }
        Ok(out)
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
    }

    fn shot(&mut self, name: &str) {
        self.ok("screenshot", json!({ "width": 1280, "height": 720 }));
        if let Some(dir) = std::env::var_os("SE_ACCES_PNG") {
            std::fs::write(Path::new(&dir).join(format!("{name}.png")), &self.png).unwrap();
        }
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn no_gpu() -> bool {
    match se_render::GpuContext::new_headless() {
        Ok(_) => false,
        Err(e) => {
            assert!(std::env::var_os("SE_REQUIRE_GPU").is_none(), "{e}");
            eprintln!("sans GPU, test ignoré : {e}");
            true
        }
    }
}

fn menu(text: &str) -> Value {
    json!({ "version": 1, "name": "menu", "focus": "menu.play", "root": {
        "type": "panel", "background": "#202020", "align": "center", "justify": "center", "gap": 12,
        "children": [
            { "type": "text", "text": "Alarme", "size": 40, "color": "#ffffff" },
            { "type": "text", "id": "menu.help", "text": "Coupe l'alarme pour gagner", "size": 18, "color": text },
            { "type": "button", "id": "menu.play", "text": "Jouer", "action": "play" },
            { "type": "button", "id": "menu.access", "text": "Accessibilité", "action": "open:options.accessibility" }
        ] } })
}

/// Un écran entier qui passe du noir au blanc tous les `ticks` ticks.
fn strobe(ticks: u32) -> String {
    format!(
        "--!strict\nfunction on_tick(self: number, dt: number)\n    local d = entity.get(self, \"Data\")\n    d.n += 1\n    entity.set(self, \"Data\", d)\n    local s = entity.get(self, \"Sprite\")\n    local v = if math.floor(d.n / {ticks}) % 2 == 0 then 1 else 0\n    s.color = {{ v, v, v, 1 }}\n    entity.set(self, \"Sprite\", s)\nend\n"
    )
}

#[test]
fn a_booby_trapped_project_is_reported_then_fixed() {
    if no_gpu() {
        return;
    }
    let mut rig = Rig::new("acces_piege");
    let write = |rig: &Rig, text: &str, ticks: u32| {
        std::fs::write(rig.root.join("ui/menu.seui"), menu(text).to_string()).unwrap();
        std::fs::write(rig.root.join("scripts/alarme.luau"), strobe(ticks)).unwrap();
    };
    write(&rig, "#4a4a4a", 2);
    rig.ok(
        "create_entity",
        json!({ "components": {
            "Name": "alarme",
            "Transform": { "translation": [0, 0] },
            "Sprite": { "image": "@white", "size": [40, 24], "color": [0, 0, 0, 1] },
            "Data": { "n": 0 },
            "Script": { "path": "alarme.luau" }
        } }),
    );
    let report = rig.ok("check_accessibility", json!({}));
    let contrast: Vec<&Value> = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["rule"] == "contrast")
        .collect();
    assert_eq!(contrast.len(), 1, "{report:#}");
    assert!(
        contrast[0]["problem"]
            .as_str()
            .unwrap()
            .contains("Coupe l'alarme")
    );
    assert_eq!(report["ok"], false);
    // 20 ticks par seconde, un changement tous les deux ticks : cinq flashs par seconde.
    let flashes = rig.ok("check_flashes", json!({ "seconds": 2 }));
    assert_eq!(flashes["report"]["dangerous"], true, "{flashes:#}");
    assert_eq!(flashes["finding"]["rule"], "flash");

    // Corrigé : texte clair, un flash par seconde.
    write(&rig, "#e8e8e8", 10);
    rig.ok("reload_script", json!({ "path": "alarme.luau" }));
    let report = rig.ok("check_accessibility", json!({}));
    assert_eq!(report["errors"], 0, "{report:#}");
    let flashes = rig.ok("check_flashes", json!({ "seconds": 3 }));
    assert_eq!(flashes["report"]["dangerous"], false, "{flashes:#}");
    assert!(flashes["report"]["frames"].as_u64().unwrap() >= 60);
}

#[test]
fn the_menu_is_read_aloud_and_the_controls_adapt() {
    let mut rig = Rig::new("acces_lecture");
    std::fs::write(rig.root.join("ui/menu.seui"), menu("#e8e8e8").to_string()).unwrap();
    std::fs::write(
        rig.root.join("input.toml"),
        "version = 2\n[actions]\nmove_left = [\"Key:KeyA\", \"PadAxis:LeftStickX-\"]\nmove_right = [\"Key:KeyD\", \"PadAxis:LeftStickX+\"]\nsprint = [\"Key:ShiftLeft\", \"Pad:RightTrigger2\"]\nfire = [\"Mouse:Left\", \"Pad:South\"]\n",
    )
    .unwrap();
    rig.open("menu");
    let said = rig.ok("read_screen_aloud", json!({}));
    assert_eq!(said["screen"]["title"], "Alarme");
    assert_eq!(said["screen"]["focus"], "Jouer, bouton");
    // L'écran d'options du moteur s'ouvre sans avoir été importé, et tout y est nommé.
    rig.ok("ui_click", json!({ "key": "menu.access" }));
    let said = rig.ok("read_screen_aloud", json!({}));
    assert_eq!(said["screen"]["screen"], "options.accessibility");
    assert!(said["screen"]["unnamed"].is_null(), "{said:#}");

    let set = rig.ok(
        "set_input_assist",
        json!({ "values": { "one_hand": "left", "toggle": ["sprint"], "aim_assist": 0.5 } }),
    );
    assert_eq!(set["assist"]["one_hand"], "left");
    assert_eq!(set["suggested_auto_repeat"], json!(["fire"]));
    // La souris reste, mais plus rien ne l'exige : une touche et un bouton à gauche.
    let fire = set["one_hand_layouts"]["left"]["first"]["fire"].to_string();
    assert!(fire.contains("Key:") && fire.contains("Pad:"), "{fire}");
    assert!(!fire.contains("South"), "{fire}");
    let refused = rig
        .call(
            "set_input_assist",
            json!({ "values": { "toggle": ["voler"] } }),
        )
        .unwrap_err();
    assert!(
        refused.contains("voler") && refused.contains("sprint"),
        "{refused}"
    );
    rig.ok("undo", json!({}));
    let back = rig.ok("get_input_assist", json!({}));
    assert_eq!(back["assist"]["one_hand"], "both");
}

#[test]
fn a_deaf_player_sees_where_a_sound_comes_from() {
    let mut rig = Rig::new("acces_sons");
    rig.ok(
        "create_entity",
        json!({ "components": {
            "Name": "sirene",
            "Transform": { "translation": [6, 0] },
            "AudioEmitter": { "sound": "audio/sirene_police.ogg", "looping": true, "playing": true }
        } }),
    );
    let sounds = rig.ok("get_visible_sounds", json!({}));
    assert_eq!(sounds["sounds"][0]["text"], "Sirene police", "{sounds:#}");
    let direction = sounds["sounds"][0]["direction"].as_f64().unwrap();
    assert!((direction - 90.0).abs() < 1.0, "à droite : {direction}");
    if no_gpu() {
        return;
    }
    rig.shot("sons_sans");
    let without = rig.png.clone();
    rig.engine
        .world
        .insert_resource(se_ui::AccessibilitySettings {
            sound_captions: true,
            ..se_ui::AccessibilitySettings::default()
        });
    rig.shot("sons_avec");
    assert_ne!(without, rig.png, "le son est dessiné");
}

#[test]
fn the_new_options_screens_are_drawn() {
    if no_gpu() {
        return;
    }
    let mut rig = Rig::new("acces_ecrans");
    std::fs::write(rig.root.join("ui/menu.seui"), menu("#e8e8e8").to_string()).unwrap();
    rig.open("menu");
    for screen in ["options.accessibility", "options.assist"] {
        rig.ok("ui_open", json!({ "screen": screen }));
        rig.shot(screen);
        assert!(rig.png.len() > 5_000);
    }
}

#[test]
fn the_engine_screens_draw_over_a_bright_game() {
    if no_gpu() {
        return;
    }
    let mut rig = Rig::new("acces_moteur");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ui");
    let screens = ["hud", "main", "pause", "radial", "inventory"];
    for name in screens {
        let file = format!("{name}.seui");
        std::fs::copy(source.join(&file), rig.root.join("ui").join(&file)).unwrap();
    }
    let icon = "branding/png/icone";
    std::fs::create_dir_all(rig.root.join(icon)).unwrap();
    std::fs::copy(
        source.join("..").join(icon).join("icone_128.png"),
        rig.root.join(icon).join("icone_128.png"),
    )
    .unwrap();
    rig.open("main");
    // Un décor tout blanc : le pire pour des textes clairs.
    rig.engine.world.spawn((
        se_ecs::Transform::default(),
        se_ecs::Sprite {
            size: [500.0, 500.0].into(),
            ..se_ecs::Sprite::new("@white")
        },
    ));
    for name in screens {
        rig.ok("ui_open", json!({ "screen": name }));
        rig.shot(&format!("ecran_{name}"));
    }
}
