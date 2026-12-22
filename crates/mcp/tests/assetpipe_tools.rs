//! Phase 60 : l'IA pilote tout le pipeline d'assets par MCP — assets inutilisés, rapport de
//! tailles, atlas, KTX2, import PSD, prefabs imbriqués et variantes, instanciation, undo.

#![allow(clippy::unwrap_used)]

use se_command::{CommandHistory, existing_ids};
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
    fn new() -> Self {
        Self::new_in("pipeline")
    }

    fn new_in(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("se_assetpipe_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let assets = root.join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(
            root.join("jeu.seproj"),
            "version = 1\nname = \"Test\"\nstart_scene = \"scenes/main.sescene\"\n",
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

    fn write(&self, rel: &str, bytes: &[u8]) {
        let p = self.assets.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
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

fn png(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
    se_assetpipe::encode_png(w, h, &rgba.repeat((w * h) as usize)).unwrap()
}

#[test]
fn ai_drives_asset_pipeline_and_prefabs() {
    let mut h = Harness::new();
    h.write(
        "scenes/main.sescene",
        br#"{"version": 1, "entities": [
        {"components": {"Name": "a", "Sprite": {"image": "img/a.png", "size": [1, 1]}, "Transform": {"translation": [5.0, 1.0], "rotation": 0.0, "scale": [1.0, 1.0]}}},
        {"components": {"Name": "b", "Sprite": {"image": "img/b.png", "size": [1, 1]}, "Transform": {"translation": [6.0, 1.0], "rotation": 0.0, "scale": [1.0, 1.0]}}}
    ]}"#,
    );
    h.write("img/a.png", &png(8, 8, [255, 0, 0, 255]));
    h.write("img/b.png", &png(8, 8, [0, 0, 255, 255]));
    h.write("img/vieux.png", &png(64, 64, [9, 9, 9, 255]));
    h.write("audio/inutile.ogg", b"OggS....");

    // Assets inutilisés (racines lues dans le .seproj).
    let unused = h.ok("find_unused_assets", json!({}));
    let paths: Vec<&str> = unused["unused"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["audio/inutile.ogg", "img/vieux.png"]);

    // Rapport simulé : rien n'est modifié.
    let report = h.ok("asset_report", json!({}));
    assert!(report["bytes_after"].as_u64().unwrap() < report["bytes_before"].as_u64().unwrap());
    assert!(h.assets.join("img/vieux.png").is_file());

    // Atlas + réécriture de la scène, puis undo.
    let atlas = h.ok("build_atlas", json!({"output": "atlas/decor.png"}));
    assert_eq!(atlas["rewritten"][0]["sprites"], 2);
    let scene = std::fs::read_to_string(h.assets.join("scenes/main.sescene")).unwrap();
    assert!(
        scene.contains("atlas/decor.png") && scene.contains("region"),
        "{scene}"
    );
    h.ok("undo", json!({}));
    assert!(!h.assets.join("atlas/decor.png").exists());
    let scene = std::fs::read_to_string(h.assets.join("scenes/main.sescene")).unwrap();
    assert!(scene.contains("img/a.png"));

    // KTX2 BC7.
    let tex = h.ok("compress_textures", json!({"images": ["img/vieux.png"]}));
    assert_eq!(tex[0]["vram_after"], 64 * 64);
    let img = se_render::ImageData::from_file(h.assets.join("img/vieux.ktx2")).unwrap();
    assert_eq!(img.width(), 64);
    assert_eq!(
        img.compressed_format(),
        Some(se_render::ktx2::TextureFormat::Bc7Srgb)
    );

    // Import PSD (fichier 2×2 minimal).
    let mut psd = Vec::new();
    psd.extend_from_slice(b"8BPS");
    psd.extend_from_slice(&1_u16.to_be_bytes());
    psd.extend_from_slice(&[0; 6]);
    psd.extend_from_slice(&3_u16.to_be_bytes());
    psd.extend_from_slice(&2_u32.to_be_bytes());
    psd.extend_from_slice(&2_u32.to_be_bytes());
    psd.extend_from_slice(&8_u16.to_be_bytes());
    psd.extend_from_slice(&3_u16.to_be_bytes());
    psd.extend_from_slice(&[0; 12]);
    psd.extend_from_slice(&0_u16.to_be_bytes());
    psd.extend_from_slice(&[10, 10, 10, 10, 20, 20, 20, 20, 30, 30, 30, 30]);
    h.write("sources/logo.psd", &psd);
    h.ok("import_asset", json!({"path": "sources/logo.psd"}));
    assert!(h.assets.join("sources/logo.png").is_file());
    assert!(
        h.call("import_asset", json!({"path": "sources/logo.psd"}))
            .unwrap_err()
            .contains("confirmation")
    );

    // Prefabs : depuis des entités du monde, imbriqué, variante, instanciation.
    h.ok("load_scene", json!({"path": "scenes/main.sescene"}));
    let ids: Vec<u64> = existing_ids(&mut h.engine.world)
        .iter()
        .map(|i| i.0)
        .collect();
    h.ok(
        "prefab_create",
        json!({"path": "prefabs/paire.seprefab", "ids": ids}),
    );
    let text = std::fs::read_to_string(h.assets.join("prefabs/paire.seprefab")).unwrap();
    assert!(
        text.contains("\"version\": 2") && text.contains("\"b\""),
        "{text}"
    );
    h.ok("prefab_create", json!({"path": "prefabs/groupe.seprefab", "entities": [
        {"name": "gauche", "prefab": "prefabs/paire.seprefab", "transform": {"translation": [-10.0, 0.0]}},
        {"name": "droite", "prefab": "prefabs/paire.seprefab", "transform": {"translation": [10.0, 0.0]}}
    ]}));
    h.ok(
        "prefab_variant",
        json!({"path": "prefabs/groupe_rouge.seprefab", "base": "prefabs/groupe.seprefab",
        "overrides": {"droite/b": {"Sprite": {"color": [1.0, 0.0, 0.0, 1.0]}}}}),
    );
    let err = h
        .call("prefab_variant", json!({"path": "prefabs/x.seprefab", "base": "prefabs/groupe.seprefab", "overrides": {"zzz": {}}}))
        .unwrap_err();
    assert!(err.contains("zzz") && err.contains("gauche/a"), "{err}");
    let before = existing_ids(&mut h.engine.world).len();
    let inst = h.ok("prefab_instantiate", json!({"path": "prefabs/groupe_rouge.seprefab", "name": "g1", "transform": {"translation": [0.0, 100.0]}}));
    assert_eq!(inst["ids"].as_array().unwrap().len(), 4);
    assert_eq!(existing_ids(&mut h.engine.world).len(), before + 4);
    let names: Vec<&str> = inst["names"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["g1/gauche/a", "g1/gauche/b", "g1/droite/a", "g1/droite/b"]
    );
    // « b » était à (6, 1), relatif à « a » (5, 1) → (1, 0) ; + droite (10, 0) + instance (0, 100).
    let id = inst["ids"][3].as_u64().unwrap();
    let t = h.ok("get_component", json!({"id": id, "name": "Transform"}));
    assert_eq!(t["translation"], json!([11.0, 100.0]));
    let s = h.ok("get_component", json!({"id": id, "name": "Sprite"}));
    assert_eq!(s["color"], json!([1.0, 0.0, 0.0, 1.0]));
    h.ok("undo", json!({}));
    assert_eq!(existing_ids(&mut h.engine.world).len(), before);
}

/// Phase 134 : le même projet se construit pour PC et pour mobile, tout par MCP.
#[test]
fn ai_builds_a_mobile_package() {
    let mut h = Harness::new_in("mobile");
    h.write("img/mur.png", &png(64, 64, [200, 120, 40, 255]));
    h.write("img/mur_n.png", &png(64, 64, [128, 128, 255, 255]));
    h.write(
        "scenes/main.sescene",
        br#"{"version": 2, "entities": [{"id": 1, "components": {
            "Sprite": {"image": "img/mur.png", "size": [2, 2]},
            "SpriteNormal": {"image": "img/mur_n.png"}}}]}"#,
    );
    // Le projet est en pixel art (filtre par défaut) : ces deux images demandent la
    // compression dans leur fiche.
    for path in ["img/mur.png", "img/mur_n.png"] {
        h.ok(
            "asset_import_settings",
            json!({"path": path, "compress": "compressed"}),
        );
    }
    let formats = |textures: &Value| -> Vec<String> {
        let list = textures.as_array().unwrap();
        let mut out: Vec<String> = list
            .iter()
            .map(|t| t["format"].as_str().unwrap().to_owned())
            .collect();
        out.sort_unstable();
        out
    };
    let report = h.ok("asset_report", json!({}));
    assert_eq!(formats(&report["textures"]), ["BC5", "BC7 sRGB"]);
    let report = h.ok("asset_report", json!({"target": "mobile_etc2"}));
    assert_eq!(formats(&report["textures"]), ["EAC RG", "ETC2 sRGB"]);
    let error = h.call("asset_report", json!({"target": "console"}));
    assert!(error.unwrap_err().contains("pc, mobile, mobile_etc2"));

    h.ok("build_game", json!({"platform": "mobile"}));
    let status = (0..600)
        .find_map(|_| {
            let status = h.ok("build_status", json!({}));
            if status["state"] == "running" {
                std::thread::sleep(std::time::Duration::from_millis(50));
                return None;
            }
            Some(status)
        })
        .unwrap();
    assert_eq!(status["state"], "done", "{status}");
    let report = &status["report"];
    assert_eq!(formats(&report["textures"]), ["ASTC 4×4", "ASTC 4×4 sRGB"]);
    assert!(std::path::Path::new(report["pak"].as_str().unwrap()).is_file());

    // Conversion à la main, avec le rôle de l'image.
    let done = h.ok(
        "compress_textures",
        json!({"images": ["img/mur_n.png"], "target": "mobile", "usage": "normal"}),
    );
    assert_eq!(done[0]["format"], "ASTC 4×4");
    h.ok("undo", json!({}));
    assert!(!h.assets.join("img/mur_n.ktx2").exists());
    let _ = std::fs::remove_dir_all(h.assets.parent().unwrap());
}
