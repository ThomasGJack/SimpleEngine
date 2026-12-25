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

/// Phase 128, critère refait par l'IA : « ajoute un volume pour les pas, baisse la musique
/// quand quelqu'un parle, et vérifie que ça ne sature pas même si on débranche le casque ».
#[test]
fn ai_mixes_the_game_and_proves_it() {
    let mut h = Harness::new("console");
    // Sans aucun réglage, tout existe déjà.
    let console = json_of(&h.ok("audio_console", json!({})));
    assert_eq!(console["buses"].as_array().unwrap().len(), 6);
    let check = json_of(&h.ok("audio_mix_check", json!({ "unplug": true })));
    assert_eq!(check["mix"]["sounds"], 200);
    assert_eq!(check["mix"]["saturated"], 0);
    assert!(check["mix"]["would_saturate"].as_u64().unwrap() > 50_000);
    assert_eq!(check["device"]["ok"], true, "{check}");
    assert!((check["ducking"][0]["during_db"].as_f64().unwrap() + 10.0).abs() < 0.2);

    h.ok(
        "set_audio_bus",
        json!({ "name": "footsteps", "parent": "effects", "volume": 0.6 }),
    );
    h.ok(
        "set_audio_ducking",
        json!({ "trigger": "voice", "amount_db": -18 }),
    );
    h.ok(
        "set_audio_mix",
        json!({ "name": "combat", "volumes": { "ambience": 0.3 }, "music_state": "combat" }),
    );
    let check = json_of(&h.ok(
        "audio_mix_check",
        json!({ "bus": "footsteps", "sound": "audio/radio.ogg", "mix": "combat", "secs": 0.5 }),
    ));
    assert_eq!(check["mix"]["ok"], true, "{check}");
    assert!((check["ducking"][0]["during_db"].as_f64().unwrap() + 18.0).abs() < 0.3);
    let text = std::fs::read_to_string(h.assets.join("audio/mixer.toml")).unwrap();
    assert!(text.contains("footsteps") && text.contains("version = 1"));

    // Le jeu en cours suit, et tout s'annule.
    h.ok("request_audio_mix", json!({ "mix": "combat" }));
    let director = h.engine.world.resource::<se_audio::MixDirector>();
    assert_eq!(director.requested(), Some("combat"));
    h.ok("undo", json!({}));
    let console = json_of(&h.ok("audio_console", json!({})));
    assert!(!console["mixes"].to_string().contains("combat"));
    assert!(console["buses"].to_string().contains("footsteps"));

    // Erreurs utiles, confirmation avant suppression.
    let err = h
        .call(
            "set_audio_mix",
            json!({ "name": "nuit", "volumes": { "grillons": 1 } }),
        )
        .unwrap_err();
    assert!(
        err.contains("« grillons » inconnu") && err.contains("footsteps"),
        "{err}"
    );
    let err = h
        .call(
            "set_audio_bus",
            json!({ "name": "footsteps", "remove": true }),
        )
        .unwrap_err();
    assert!(err.contains("confirm"), "{err}");
    h.ok(
        "set_audio_bus",
        json!({ "name": "footsteps", "remove": true, "confirm": true }),
    );
    assert!(
        h.call("audio_status", json!({}))
            .unwrap_err()
            .contains("audio_mix_check")
    );
    std::fs::remove_dir_all(&h.assets).unwrap();
}

/// Phase 129, critère refait par l'IA : la mesure est conforme, et une radio placée à droite,
/// puis derrière une porte qu'on ferme, s'entend bien là où elle est.
#[test]
fn ai_places_sounds_around_the_player_and_proves_it() {
    let mut h = Harness::new("relief-sonore");
    let check = json_of(&h.ok("audio_space_check", json!({ "size": [6, 3, 5] })));
    assert_eq!(check["ok"], true, "{check}");

    let wall = |h: &mut Harness, name: &str, at: [f64; 3], size: [f64; 3], material: &str| {
        let made = h.ok(
            "create_entity",
            json!({ "name": name, "components": {
                "Transform3d": { "translation": at },
                "AudioOccluder": { "size": size, "material": material }
            }}),
        );
        json_of(&made)["id"].as_u64().unwrap()
    };
    h.ok(
        "create_entity",
        json!({ "name": "radio", "components": {
            "Transform3d": { "translation": [4, 1.5, 0] },
            "AudioEmitter": { "sound": "audio/radio.ogg", "looping": true, "max_distance": 30 }
        }}),
    );
    let record = |h: &mut Harness, x: f64| {
        let r = json_of(&h.ok(
            "audio_record",
            json!({ "secs": 1, "listener": [x, 1.5, 0], "look_at": [x, 1.5, -5] }),
        ));
        assert_eq!(r["sources"], 1, "{r}");
        let db = |ear: &str| r[ear][1].as_f64().unwrap();
        (db("left_db"), db("right_db"))
    };
    let (left, right) = record(&mut h, 0.0);
    assert!(right > left + 3.0, "à droite : {left} / {right}");
    let (left, right) = record(&mut h, 8.0);
    assert!(left > right + 3.0, "à gauche : {left} / {right}");
    let bytes = std::fs::read(h.assets.join("captures/ecoute.wav")).unwrap();
    assert!(bytes.starts_with(b"RIFF") && bytes.len() > 180_000);

    // Deux pièces fermées, une porte entre elles.
    for z in [-3.0, 3.0] {
        wall(&mut h, "mur", [2.0, 1.5, z], [12.0, 3.0, 0.2], "brick");
    }
    for x in [-4.0, 8.0] {
        wall(&mut h, "pignon", [x, 1.5, 0.0], [0.2, 3.0, 6.2], "brick");
    }
    for y in [-0.1, 3.1] {
        wall(&mut h, "dalle", [2.0, y, 0.0], [12.4, 0.2, 6.4], "concrete");
    }
    wall(
        &mut h,
        "cloison",
        [2.0, 1.5, -1.8],
        [0.2, 3.0, 2.4],
        "brick",
    );
    wall(&mut h, "cloison", [2.0, 1.5, 1.8], [0.2, 3.0, 2.4], "brick");
    let hear = |h: &mut Harness| json_of(&h.ok("audio_probe", json!({ "listener": [0, 1.5, 2] })));
    let open = hear(&mut h);
    assert!(
        open["listener"]["room"]["t60"][3].as_f64().unwrap() > 0.5,
        "{open}"
    );
    wall(&mut h, "porte", [2.0, 1.5, 0.0], [0.05, 3.0, 1.2], "door");
    let shut = hear(&mut h);
    let of = |v: &Value, what: &str| v["emitters"][0]["hearing"][what].as_f64().unwrap();
    assert!(of(&shut, "gain") < of(&open, "gain") * 0.4, "{open} {shut}");
    assert!(of(&shut, "cutoff_hz") < 2000.0, "{shut}");

    // L'essai à l'aveugle est prêt à écouter, et l'écoute se choisit.
    let kit = json_of(&h.ok("audio_blind_test", json!({ "count": 6 })));
    assert_eq!(kit["sounds"].as_array().unwrap().len(), 6);
    assert!(h.assets.join("captures/ecoute/06.wav").exists());
    h.ok("set_audio_listening", json!({ "mode": "headphones" }));
    let choice = h.engine.world.resource::<se_audio::ListeningChoice>();
    assert_eq!(choice.0, se_audio::Listening::Headphones);
    let err = h
        .call("set_audio_listening", json!({ "mode": "casque" }))
        .unwrap_err();
    assert!(err.contains("headphones"), "{err}");
    std::fs::remove_dir_all(&h.assets).unwrap();
}

/// Phase 130, critère refait par l'IA : la caisse en bois sur du métal sonne juste sans script,
/// deux matières s'essaient, les volumes se règlent et s'annulent.
#[test]
fn ai_checks_and_tunes_the_sounds_of_the_world() {
    let mut h = Harness::new("sons-du-monde");
    let check = json_of(&h.ok("world_sound_check", json!({})));
    assert_eq!(check["ok"], true, "{check}");
    assert_eq!(check["drop"]["quiet_at_rest"], true);

    let level = |v: &Value| v["knocks"][0]["level"].as_f64().unwrap();
    let mut fall = |height: f64| {
        json_of(&h.ok(
            "world_sound_check",
            json!({ "object": "glass", "floor": "granite", "side": 0.3, "height": height }),
        ))
    };
    let (low, high) = (fall(0.2), fall(2.0));
    assert!(level(&high) > level(&low) + 5.0, "{low} {high}");
    let err = h
        .call("world_sound_check", json!({ "object": "kryptonite" }))
        .unwrap_err();
    assert!(err.contains("kryptonite"), "{err}");

    h.ok("set_world_sounds", json!({ "steps": 0.5 }));
    let console = json_of(&h.ok("audio_console", json!({})));
    assert_eq!(console["world"]["steps"], 0.5, "{console}");
    assert_eq!(console["world"]["impacts"], 1.0);
    h.ok("undo", json!({}));
    let console = json_of(&h.ok("audio_console", json!({})));
    assert_eq!(console["world"]["steps"], 1.0);
    std::fs::remove_dir_all(&h.assets).unwrap();
}

/// Bruit de la casse, refait par l'IA : une vitre créée, frappée puis écoutée, sans script.
#[test]
fn ai_breaks_a_window_and_hears_it() {
    let mut h = Harness::new("casse");
    se_physics::register_physics3d_components(&mut h.engine.registry).unwrap();
    se_destruction::register_destruction_components(&mut h.engine.registry).unwrap();
    se_liquid::install_liquids(&mut h.engine);
    se_destruction::install_physics_with_destruction(
        &mut h.engine,
        se_physics::Physics3dConfig::default(),
    );
    se_audio::contact::install_world_sounds(&mut h.engine).unwrap();
    let made = json_of(&h.ok("destruction_object", json!({ "kind": "pane" })));
    let id = made["id"].as_u64().unwrap();
    h.engine.run_ticks(2);
    h.ok(
        "destruction_hit",
        json!({ "id": id, "speed": 12, "mass": 5 }),
    );
    h.engine.run_ticks(3);
    let sounds = json_of(&h.ok("world_sounds", json!({ "limit": 64 })));
    let list = sounds["latest_first"].as_array().unwrap();
    let broken = list.iter().find(|s| s["kind"] == "break").unwrap();
    assert_eq!(broken["bodies"][0]["material"], "glass", "{broken}");
    assert!(broken["burst"]["pieces"].as_u64().unwrap() > 1, "{broken}");
    assert!(broken["level"].as_f64().unwrap() > 80.0, "{broken}");
    h.ok("set_world_sounds", json!({ "breaks": 0.5 }));
    let console = json_of(&h.ok("audio_console", json!({})));
    assert_eq!(console["world"]["breaks"], 0.5, "{console}");
    std::fs::remove_dir_all(&h.assets).unwrap();
}

/// Phase 195 : « compare le bruit de ce verre à la référence ».
#[test]
fn a_computed_sound_is_compared_to_the_real_one() {
    let mut h = Harness::new("reference");
    let board = json_of(&h.ok("sound_reference", json!({})));
    assert!(board["objects"].as_array().unwrap().len() >= 5);

    let glass = json_of(&h.ok("sound_reference", json!({ "object": "verre" })));
    assert!(
        glass["check"]["pitch_percent"].as_f64().unwrap() < 5.0,
        "{glass}"
    );
    for side in ["real", "computed"] {
        let spectrum = &glass["comparison"][side]["spectrum"];
        assert!(spectrum.as_array().unwrap().len() > 10);
    }
    for file in ["measured_sound", "computed_sound"] {
        assert!(h.assets.join(glass[file].as_str().unwrap()).exists());
    }
    let err = h
        .call("sound_reference", json!({ "object": "tambour" }))
        .unwrap_err();
    assert!(err.contains("verre_a_pied"), "{err}");

    // Sans enregistrement, les deux outils disent où les poser.
    for (tool, args) in [
        ("sound_reference", json!({ "recording": "verre" })),
        ("sound_blind_test", json!({})),
    ] {
        let err = h.call(tool, args).unwrap_err();
        assert!(err.contains("references/sons"), "{err}");
    }

    let folder = h.assets.join("references/sons");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::copy(
        h.assets.join(glass["measured_sound"].as_str().unwrap()),
        folder.join("verre.wav"),
    )
    .unwrap();
    std::fs::write(
        folder.join("verre.toml"),
        "name = \"Verre\"\nsound = \"verre.wav\"\nsource = \"essai\"\nkind = \"impact\"\nfloor = \"concrete\"\ndrop = 0.1\n[object]\nmaterial = \"glass\"\nradius = 0.03\nheight = 0.05\nwall = 0.0008\n",
    )
    .unwrap();
    let judged = json_of(&h.ok("sound_reference", json!({ "recording": "verre" })));
    assert!(judged["comparison"]["spectral_db"].as_f64().unwrap() > 0.0);
    assert!(
        judged["level_db"].is_null(),
        "micro non étalonné : {judged}"
    );
    let kit = json_of(&h.ok("sound_blind_test", json!({ "count": 3 })));
    assert_eq!(kit["pairs"].as_array().unwrap().len(), 1);
    assert!(h.assets.join("captures/reference/paire_01_b.wav").exists());
    std::fs::remove_dir_all(&h.assets).unwrap();
}
