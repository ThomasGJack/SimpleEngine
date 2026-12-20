//! Phase 55 pilotée par l'IA : par MCP seulement, l'IA construit une maison sonore (pièces,
//! murs, porte, radio, auditeur), vérifie occlusion et réverbération avec `audio_probe` et
//! `audio_map`, définit la musique dynamique et passe en combat.

#![allow(clippy::unwrap_used)]

use se_audio::{MusicDirector, register_audio_components};
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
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
        let assets =
            std::env::temp_dir().join(format!("se_audio_mcp_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(assets.join("audio")).unwrap();
        let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/audio");
        for f in ["radio.ogg", "music_exploration.ogg", "music_combat.ogg"] {
            std::fs::copy(repo.join(f), assets.join("audio").join(f)).unwrap();
        }
        let mut engine = Engine::new(20.0).unwrap();
        register_audio_components(&mut engine.registry).unwrap();
        Self {
            engine,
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

    fn ok(&mut self, tool: &str, args: Value) -> Vec<ToolContent> {
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
    }

    fn entity(&mut self, components: Value) {
        self.ok("create_entity", json!({ "components": components }));
    }
}

fn json_of(content: &[ToolContent]) -> Value {
    content
        .iter()
        .find_map(|c| match c {
            ToolContent::Text(t) => serde_json::from_str(t).ok(),
            _ => None,
        })
        .unwrap()
}

fn wall(h: &mut Harness, name: &str, at: [f32; 3], size: [f32; 3], material: &str) {
    h.entity(json!({
        "Name": name,
        "Transform3d": { "translation": at },
        "AudioOccluder": { "size": size, "material": material }
    }));
}

fn build_house(h: &mut Harness) {
    h.entity(json!({"Name": "joueur", "Transform3d": {"translation": [-1, 1.7, 0]}, "AudioListener": {}}));
    h.entity(json!({"Name": "salon", "Transform3d": {"translation": [-2, 1.5, 0]}, "ReverbZone": {"size": [6, 3, 8], "preset": "room"}}));
    h.entity(json!({"Name": "sdb", "Transform3d": {"translation": [3, 1.5, 0]}, "ReverbZone": {"size": [4, 3, 8], "preset": "bathroom"}}));
    wall(h, "nord", [0.0, 1.5, -4.0], [10.2, 3.0, 0.2], "brick");
    wall(h, "ouest", [-5.0, 1.5, 0.0], [0.2, 3.0, 8.0], "brick");
    wall(h, "est", [5.0, 1.5, 0.0], [0.2, 3.0, 8.0], "brick");
    wall(h, "sud", [0.0, 1.5, 4.0], [10.2, 3.0, 0.2], "brick");
    wall(h, "cloison", [1.0, 1.5, 0.0], [0.2, 3.0, 8.0], "wood");
    h.entity(json!({"Name": "radio", "Transform3d": {"translation": [-3.5, 1, -2.5]}, "AudioEmitter": {"sound": "audio/radio.ogg", "max_distance": 25}}));
}

#[test]
fn ai_builds_and_checks_a_sound_house() {
    let mut h = Harness::new("maison");
    build_house(&mut h);

    let inside = json_of(&h.ok("audio_probe", json!({})));
    assert_eq!(inside["listener"]["zone"], "salon");
    let radio = &inside["emitters"][0]["hearing"];
    assert_eq!(radio["obstacles"], 0);

    let bath = json_of(&h.ok("audio_probe", json!({"listener": [3, 1.7, -1]})));
    assert_eq!(bath["listener"]["zone"], "sdb");
    let muffled = &bath["emitters"][0]["hearing"];
    assert_eq!(muffled["obstacles"], 1);
    assert!(muffled["cutoff_hz"].as_f64().unwrap() < 6000.0, "{muffled}");
    assert!(
        bath["listener"]["reverb"]["feedback"].as_f64().unwrap()
            > inside["listener"]["reverb"]["feedback"].as_f64().unwrap()
    );

    let outside = json_of(&h.ok("audio_probe", json!({"listener": [0, 1.7, 12]})));
    assert!(outside["listener"]["zone"].is_null());

    let err = h.call("audio_probe", json!({"id": 999})).unwrap_err();
    assert!(err.contains("sources existantes"), "{err}");

    let map = h.ok("audio_map", json!({"pixels_per_meter": 8}));
    assert!(
        map.iter()
            .any(|c| matches!(c, ToolContent::Png(p) if p.len() > 100))
    );

    let options = json_of(&h.ok("list_audio_options", json!({})));
    assert!(
        options["reverb_presets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "bathroom")
    );
}

#[test]
fn ai_sets_up_combat_music() {
    let mut h = Harness::new("musique");
    h.ok(
        "set_music_state",
        json!({"name": "exploration", "track": "audio/music_exploration.ogg", "default": true}),
    );
    h.ok(
        "set_music_state",
        json!({"name": "combat", "track": "audio/music_combat.ogg", "priority": 10, "hold_secs": 5, "fade_secs": 0.8}),
    );
    let err = h
        .call(
            "set_music_state",
            json!({"name": "combat", "track": "audio/music_exploration.ogg"}),
        )
        .unwrap_err();
    assert!(err.contains("confirm"), "{err}");
    let err = h
        .call(
            "set_music_state",
            json!({"name": "boss", "track": "audio/absente.ogg"}),
        )
        .unwrap_err();
    assert!(err.contains("introuvable"), "{err}");

    let text = std::fs::read_to_string(h.assets.join("audio/music.toml")).unwrap();
    assert!(
        text.contains("version = 1") && text.contains("music_combat.ogg"),
        "{text}"
    );

    let state = json_of(&h.ok("request_music", json!({"state": "combat", "hold_secs": 3})));
    assert_eq!(state["desired"], "combat");
    let change = h
        .engine
        .world
        .resource_mut::<MusicDirector>()
        .update(0.05)
        .unwrap();
    assert_eq!(change.state, "combat");
    let err = h
        .call("request_music", json!({"state": "boss"}))
        .unwrap_err();
    assert!(err.contains("exploration, combat"), "{err}");

    // L'écriture du fichier est annulable.
    h.ok("undo", json!({}));
    let text = std::fs::read_to_string(h.assets.join("audio/music.toml")).unwrap();
    assert!(!text.contains("music_combat.ogg"), "{text}");
}
