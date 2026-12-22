//! Validation de la phase 133 : déplacer 100 fichiers du projet de démo ne casse aucune
//! scène, que le déplacement soit fait à la main (explorateur) ou par l'IA (MCP).

#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::{Engine, asset_path, content_hash, is_tracked};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::TextureFilter;
use serde_json::{Value, json};

const MOVED: usize = 100;

struct Demo {
    root: PathBuf,
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &to.join(name));
        } else {
            std::fs::copy(entry.path(), to.join(name)).unwrap();
        }
    }
}

impl Demo {
    fn new(name: &str) -> Self {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let base = std::env::temp_dir().join(format!("se_links_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        copy_dir(&repo.join("assets"), &base.join("assets"));
        std::fs::copy(repo.join("demo.seproj"), base.join("demo.seproj")).unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        se_script::register_script_component(&mut engine.registry).unwrap();
        Self {
            root: base.join("assets"),
            engine,
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Value {
        let (request, mut rx) = McpRequest::new("claude-code", tool, args);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.root,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        let content = rx
            .try_recv()
            .unwrap()
            .unwrap_or_else(|e| panic!("{tool} : {e}"));
        content
            .iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => serde_json::from_str(t).ok(),
                _ => None,
            })
            .unwrap_or(Value::Null)
    }

    fn files(&self) -> Vec<String> {
        se_assetpipe::refs::list_files(&self.root).unwrap()
    }

    /// 100 assets désignés par leur chemin et leur nouvelle place : dossiers changés, et un
    /// fichier sur deux renommé.
    fn pairs(&self) -> Vec<(String, String)> {
        // Fichiers que le moteur ou un catalogue cherche à un endroit fixe.
        let fixed = ["fonts/", "pong/", "nedo/"];
        let used: BTreeSet<String> = self
            .links()
            .into_values()
            .flatten()
            .map(|(link, _)| link)
            .collect();
        let mut files: Vec<String> = self
            .files()
            .into_iter()
            .filter(|f| is_tracked(f) && !fixed.iter().any(|d| f.starts_with(d)))
            .collect();
        // Les assets vraiment utilisés par une scène d'abord.
        files.sort_by_key(|f| (!used.contains(f), f.clone()));
        let pairs: Vec<(String, String)> = files
            .into_iter()
            .take(MOVED)
            .enumerate()
            .map(|(i, from)| {
                let (dir, name) = from.rsplit_once('/').unwrap_or(("", &from));
                let name = if i % 2 == 0 {
                    name.to_owned()
                } else {
                    format!("nouveau_{name}")
                };
                (from.clone(), format!("range/{dir}/{name}"))
            })
            .collect();
        assert_eq!(pairs.len(), MOVED);
        pairs
    }

    /// Pour chaque scène (reconnue par sa taille et son rang) : ses liens et l'empreinte du
    /// fichier trouvé au bout, comme le moteur le cherche.
    fn links(&self) -> BTreeMap<String, Vec<(String, Option<String>)>> {
        fn strings(v: &Value, out: &mut Vec<String>) {
            match v {
                Value::String(s) => out.push(s.clone()),
                Value::Array(a) => a.iter().for_each(|v| strings(v, out)),
                Value::Object(m) => m.values().for_each(|v| strings(v, out)),
                _ => {}
            }
        }
        let mut out = BTreeMap::new();
        for scene in self.files().iter().filter(|f| f.ends_with(".sescene")) {
            let text = std::fs::read_to_string(self.root.join(scene)).unwrap();
            let mut found = Vec::new();
            strings(&serde_json::from_str(&text).unwrap(), &mut found);
            let links = found
                .into_iter()
                .filter(|s| is_tracked(s) && !s.starts_with('@') && !s.contains([' ', '#']))
                .map(|link| {
                    let base = if link.ends_with(".luau") {
                        self.root.join("scripts")
                    } else {
                        self.root.clone()
                    };
                    let hash = std::fs::read(asset_path(&base, &link))
                        .ok()
                        .map(|b| content_hash(&b));
                    (link, hash)
                })
                .collect();
            let name = scene.rsplit_once('/').map_or(scene.as_str(), |(_, n)| n);
            out.insert(name.trim_start_matches("nouveau_").to_owned(), links);
        }
        out
    }

    /// Empreintes au bout de chaque lien, sans les liens eux-mêmes.
    fn targets(&self) -> BTreeMap<String, Vec<Option<String>>> {
        self.links()
            .into_iter()
            .map(|(s, l)| (s, l.into_iter().map(|(_, h)| h).collect()))
            .collect()
    }

    /// Image d'une scène, chargée depuis le disque.
    fn picture(&self, scene: &str) -> Vec<u8> {
        let mut engine = Engine::new(20.0).unwrap();
        se_script::register_script_component(&mut engine.registry).unwrap();
        engine.load_scene(asset_path(&self.root, scene)).unwrap();
        Capturer::new(&self.root, TextureFilter::Nearest)
            .capture(
                &mut engine,
                &se_mcp::ScreenshotRequest {
                    width: 320,
                    height: 180,
                    center: None,
                    view_height: None,
                    eye: None,
                    look_at: None,
                },
            )
            .unwrap()
    }
}

fn move_file(root: &Path, from: &str, to: &str) {
    let to = root.join(to);
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::rename(root.join(from), to).unwrap();
}

/// Déplacement dans l'explorateur : un fichier sur trois part avec sa fiche, les autres sans.
#[test]
fn moving_100_files_by_hand_breaks_no_scene() {
    let mut demo = Demo::new("main");
    demo.call("asset_sync", json!({}));
    let (before, picture) = (demo.targets(), demo.picture("scenes/donjon_2d.sescene"));
    let linked: usize = before.values().map(Vec::len).sum();
    let found: usize = before.values().flatten().filter(|h| h.is_some()).count();
    assert!(found > 1000, "{found} liens valides sur {linked}");
    for (i, (from, to)) in demo.pairs().iter().enumerate() {
        move_file(&demo.root, from, to);
        if i % 3 == 0 {
            move_file(
                &demo.root,
                &se_core::meta_path(from),
                &se_core::meta_path(to),
            );
        }
    }
    // Avant toute réparation, le moteur suit déjà les fichiers déplacés.
    se_core::forget_asset_index(&demo.root);
    assert_eq!(demo.targets(), before);
    assert!(demo.picture("scenes/donjon_2d.sescene") == picture);

    let report = demo.call("asset_sync", json!({}));
    assert_eq!(report["moved"].as_object().unwrap().len(), MOVED);
    println!("{}", report["summary"]);
    assert_eq!(demo.targets(), before);
    assert!(demo.picture("scenes/donjon_2d.sescene") == picture);
    // Les chemins écrits sont les nouveaux : plus rien ne dépend des fiches.
    let state = demo.call("asset_info", json!({}));
    assert!(state["moved"].as_object().unwrap().is_empty());
    for (link, hash) in demo.links().into_values().flatten() {
        if hash.is_some() && !link.ends_with(".luau") {
            assert!(demo.root.join(&link).is_file(), "{link}");
        }
    }
    let _ = std::fs::remove_dir_all(demo.root.parent().unwrap());
}

/// L'IA range le projet en un appel, puis annule.
#[test]
fn ai_moves_100_files_and_undoes() {
    let mut demo = Demo::new("mcp");
    demo.call("asset_sync", json!({}));
    demo.call("load_scene", json!({ "path": "scenes/donjon_2d.sescene" }));
    let before = demo.targets();
    let texts = |demo: &Demo| -> BTreeMap<String, String> {
        demo.files()
            .into_iter()
            .map(|f| {
                let hash = content_hash(&std::fs::read(demo.root.join(&f)).unwrap());
                (f, hash)
            })
            .collect()
    };
    let original = texts(&demo);
    let moves: Vec<Value> = demo
        .pairs()
        .into_iter()
        .map(|(from, to)| json!({ "from": from, "to": to }))
        .collect();
    let preview = demo.call("asset_move", json!({ "moves": moves, "dry_run": true }));
    assert_eq!(texts(&demo), original, "simulation : rien n'est écrit");
    let done = demo.call("asset_move", json!({ "moves": moves }));
    assert_eq!(done["moved"], preview["moved"]);
    assert_eq!(demo.targets(), before);
    let state = demo.call("asset_info", json!({}));
    assert_eq!(state["moved"], json!({}));
    // La scène ouverte suit, sans être rechargée.
    let live: Vec<String> = demo
        .engine
        .world
        .query::<&se_ecs::Sprite>()
        .iter(&demo.engine.world)
        .map(|s| s.image.clone())
        .collect();
    assert!(live.iter().any(|i| i.starts_with("range/")), "{live:?}");

    demo.call("undo", json!({}));
    assert_eq!(texts(&demo), original);
    let _ = std::fs::remove_dir_all(demo.root.parent().unwrap());
}
