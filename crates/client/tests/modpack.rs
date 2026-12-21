//! Validation phase 89 (Greffe 4) : **l'IA crée, teste et publie un mod en une
//! conversation ; un joueur installe un modpack depuis un code court.**
//!
//! L'IA n'utilise que les outils MCP (`mod_create`, `mod_check`, `mod_test`,
//! `mod_translate`, `mod_publish`) ; le joueur tape le code court (en minuscules, avec un
//! tiret) et le client pose le mod sur le jeu depuis son profil.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use client::game::GameSource;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

struct Ai {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Ai {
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
        rx.try_recv().unwrap().map(|content| {
            let text: String = content
                .into_iter()
                .filter_map(|c| match c {
                    ToolContent::Text(t) => Some(t),
                    ToolContent::Json(v) => Some(v.to_string()),
                    ToolContent::Png(_) => None,
                })
                .collect();
            println!("  [mcp] {tool} → {text}");
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        })
    }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn ai_creates_tests_and_publishes_a_mod_and_a_player_installs_its_modpack() {
    let pid = std::process::id();
    let root = std::env::temp_dir().join(format!("se_phase89_{pid}"));
    let _ = std::fs::remove_dir_all(&root);
    let name = format!("Taxis {pid}");
    let project = root.join("taxis.seproj");
    write(
        &project,
        &format!(
            "version = 1\nname = \"{name}\"\ngame_version = \"0.1.0\"\nstart_scene = \"scenes/ville.sescene\"\n\n\
             [mods]\nenabled = true\ndata = [\"donnees/vehicules.json\"]\npermissions = [\"entities\"]\n"
        ),
    );
    write(
        &root.join("assets/donnees/vehicules.json"),
        r#"{"version": 1, "vehicules": [{"id": "bus", "vitesse": 8}]}"#,
    );
    write(
        &root.join("assets/scenes/ville.sescene"),
        r#"{"version": 1, "entities": []}"#,
    );
    let mut ai = Ai {
        engine: Engine::new(20.0).unwrap(),
        history: CommandHistory::default(),
        run: RunState { paused: true },
        log: McpLog::default(),
        assets: root.join("assets"),
    };

    // 1. L'IA crée le mod (patch de données) et l'écrit.
    let created = ai
        .call(
            "mod_create",
            json!({ "id": "ia.taxis", "name": "Taxis jaunes", "description": "Des taxis en ville", "kind": "donnees", "tags": ["vehicules"] }),
        )
        .unwrap();
    assert_eq!(created["files"][0], "patches/donnees/vehicules.json.patch");
    let dir = root.join("mods/ia.taxis");
    write(
        &dir.join("patches/donnees/vehicules.json.patch"),
        r#"{"vehicules": [{"id": "taxi_jaune", "vitesse": 14}]}"#,
    );
    write(
        &dir.join("server/main.luau"),
        "function on_start()\n    entity.create({ Name = \"taxi_jaune\" })\nend\n",
    );
    let mut manifest = se_mods::ModManifest::load(&dir).unwrap();
    manifest.permissions.requests = vec!["entities".to_owned()];
    write(&dir.join("mod.toml"), &manifest.to_toml());
    // Une erreur d'abord : une permission non accordée est signalée par mod_check.
    manifest.permissions.requests.push("db".to_owned());
    write(&dir.join("mod.toml"), &manifest.to_toml());
    let check = ai.call("mod_check", json!({ "id": "ia.taxis" })).unwrap();
    assert_eq!(check["ok"], false);
    assert!(check["problems"][0].as_str().unwrap().contains("db"));
    manifest.permissions.requests.pop();
    write(&dir.join("mod.toml"), &manifest.to_toml());

    // 2. Vérification puis test sans fenêtre.
    let check = ai.call("mod_check", json!({ "id": "ia.taxis" })).unwrap();
    assert_eq!(check["ok"], true, "{check}");
    assert_eq!(check["active"], true);
    let tested = ai
        .call("mod_test", json!({ "id": "ia.taxis", "ticks": 50 }))
        .unwrap();
    assert_eq!(tested["ok"], true, "{tested}");
    assert_eq!(tested["named_entities"], json!(["taxi_jaune"]));

    // 3. Traduction en deux temps : clés manquantes, puis textes de l'IA.
    let todo = ai
        .call("mod_translate", json!({ "id": "ia.taxis", "to": "en" }))
        .unwrap();
    assert_eq!(todo["missing"].as_array().unwrap().len(), 2);
    let done = ai
        .call(
            "mod_translate",
            json!({ "id": "ia.taxis", "to": "en", "name": "English",
                    "strings": { "ia.taxis.nom": "Yellow cabs", "ia.taxis.description": "Cabs in town" } }),
        )
        .unwrap();
    assert_eq!(done["missing"], 0);

    // 4. Publication signée dans le dépôt, avec un modpack et son code court.
    let published = ai
        .call(
            "mod_publish",
            json!({ "id": "ia.taxis", "changelog": "premiers taxis", "pack": "Ville RP", "featured": true }),
        )
        .unwrap();
    let code = published["pack_code"].as_str().unwrap().to_owned();
    assert_eq!(code.len(), se_mods::SHORT_CODE_LEN);
    assert!(root.join(".simpleengine/cle_mods.txt").is_file());
    let depot = se_mods::ModRegistry::open(&root.join("depot")).unwrap();
    let found = depot.search("taxi", &[], "", se_mods::BrowseSort::Trending);
    assert_eq!(found.len(), 1);
    assert!(found[0].featured);
    // Republier la même version est refusé avec un message clair.
    let again = ai
        .call("mod_publish", json!({ "id": "ia.taxis" }))
        .unwrap_err();
    assert!(again.contains("déjà publiée"), "{again}");

    // 5. Le joueur tape le code (minuscules, tiret) : le modpack s'installe dans son profil.
    let typed = format!("{}-{}", &code[..4], &code[4..]).to_lowercase();
    let mut game = GameSource::from_project(&project).unwrap();
    let (mods_dir, journal) = game
        .prepare_profile(
            Some("joueur"),
            Some(&root.join("depot")),
            Some(&typed),
            false,
            None,
        )
        .unwrap();
    println!("{}", journal.join("\n"));
    assert!(
        journal
            .iter()
            .any(|l| l.contains("installé : ia.taxis 0.1.0"))
    );
    let lines = game.apply_mods(Some(&mods_dir)).unwrap();
    println!("{}", lines.join("\n"));
    let data = std::fs::read_to_string(game.assets.join("donnees/vehicules.json")).unwrap();
    assert!(
        data.contains("taxi_jaune") && data.contains("bus"),
        "{data}"
    );

    let exe = se_build::ProjectFile::load(&project)
        .unwrap()
        .executable_name();
    let _ = std::fs::remove_dir_all(se_platform::paths::user_data_dir(&exe));
    let _ = std::fs::remove_dir_all(&root);
}
