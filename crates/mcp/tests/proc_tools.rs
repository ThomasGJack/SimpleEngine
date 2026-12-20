//! Phase 82 : outils MCP Semis sans GPU — graphe depuis un texte, déterminisme (même graine,
//! même monde dans un moteur neuf), ajout de nœuds par outils séparés, repères, confirmation,
//! undo, erreurs lisibles.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_command::{CommandHistory, CommandSource};
use se_core::Engine;
use se_ecs::Name;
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
    fn new(tag: &str) -> Self {
        let assets = std::env::temp_dir().join(format!("se_proc_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(&assets).unwrap();
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<(Value, Option<Vec<u8>>), String> {
        let (request, mut rx) = McpRequest::new("ia", tool, args);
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
            let mut v = Value::Null;
            let mut png = None;
            for c in content {
                match c {
                    ToolContent::Text(t) if v.is_null() => {
                        v = serde_json::from_str(&t).unwrap_or(Value::Null);
                    }
                    ToolContent::Png(p) => png = Some(p),
                    _ => {}
                }
            }
            (v, png)
        })
    }

    fn names(&mut self, prefix: &str) -> Vec<String> {
        let mut q = self.engine.world.query::<&Name>();
        let mut v: Vec<String> = q
            .iter(&self.engine.world)
            .filter(|n| n.0.starts_with(prefix))
            .map(|n| n.0.clone())
            .collect();
        v.sort();
        v
    }
}

const TEXT: &str = "Île avec forêt, un labyrinthe et un donjon sous la montagne";

#[test]
fn ai_generates_an_island_from_text_and_the_same_seed_gives_the_same_world() {
    let names: Vec<&str> = se_mcp::tool_defs().iter().map(|t| t.name).collect();
    for t in [
        "proc_terrain",
        "proc_forest",
        "proc_maze",
        "proc_dungeon",
        "proc_caves",
        "proc_rivers_roads",
        "proc_village",
        "proc_level_2d",
        "proc_graph_run",
    ] {
        assert!(names.contains(&t), "{t}");
    }

    let mut a = Rig::new("a");
    let (v, png) = a
        .call(
            "proc_graph_run",
            json!({"zone": "ile", "text": TEXT, "seed": 82}),
        )
        .unwrap();
    assert!(png.unwrap().len() > 10_000, "aperçu PNG");
    let fp = v["fingerprint"].as_str().unwrap().to_owned();
    assert!(
        v["understood"].as_array().unwrap().len() >= 4,
        "{}",
        v["understood"]
    );
    for m in [
        "coast",
        "labyrinthe.entrance",
        "donjon.entrance",
        "donjon.boss",
        "donjon.key0",
    ] {
        assert!(v["markers"][m].is_array(), "repère {m} : {}", v["markers"]);
    }
    assert!(v["plants"].as_u64().unwrap() > 500);
    assert_eq!(v["suggested_screenshots"].as_array().unwrap().len(), 3);
    // Fichiers et entités.
    assert!(a.assets.join("semis/ile.seproc").exists());
    assert!(a.assets.join("semis/ile.seterrain").exists());
    assert!(a.assets.join("semis/ile/labyrinthe.glb").exists());
    assert!(a.assets.join("semis/ile/donjon.glb").exists());
    let zone = a.names("semis ile / ");
    assert!(zone.iter().any(|n| n == "semis ile / labyrinthe"));
    assert!(zone.iter().any(|n| n == "semis ile / donjon"));
    assert!(!a.names("terrain ile").is_empty(), "terrain cuit");

    // Même graine dans un moteur neuf → même monde ; autre graine → autre monde.
    let mut b = Rig::new("b");
    let (vb, _) = b
        .call(
            "proc_graph_run",
            json!({"zone": "ile", "text": TEXT, "seed": 82}),
        )
        .unwrap();
    assert_eq!(vb["fingerprint"], fp);
    assert_eq!(b.names("semis ile / "), zone);
    assert_eq!(
        std::fs::read(b.assets.join("semis/ile/donjon.glb")).unwrap(),
        std::fs::read(a.assets.join("semis/ile/donjon.glb")).unwrap()
    );
    let (vc, _) = b
        .call(
            "proc_graph_run",
            json!({"zone": "ile2", "text": TEXT, "seed": 83, "dry_run": true}),
        )
        .unwrap();
    assert_ne!(vc["fingerprint"], fp);
    assert_eq!(vc["written"], false);

    // Remplacer le graphe demande une confirmation.
    let err = a
        .call(
            "proc_graph_run",
            json!({"zone": "ile", "text": "plaine avec un village", "seed": 1}),
        )
        .unwrap_err();
    assert!(
        err.contains("confirm") && err.contains("labyrinthe"),
        "{err}"
    );

    // Undo de l'éditeur : la zone disparaît.
    a.history
        .undo(
            &mut a.engine.world,
            &a.engine.registry,
            CommandSource::Editor,
        )
        .unwrap();
    assert!(a.names("semis ile / ").is_empty());
    assert!(!a.assets.join("semis/ile.seproc").exists());
}

#[test]
fn ai_builds_a_zone_tool_by_tool() {
    let mut r = Rig::new("outils");
    let z = json!("val");
    r.call(
        "proc_terrain",
        json!({"zone": z, "kind": "plains", "size": 512, "resolution": 4, "seed": 3}),
    )
    .unwrap();
    let (v, _) = r
        .call(
            "proc_maze",
            json!({"zone": z, "width": 8, "height": 8, "levels": 2, "seed": 5}),
        )
        .unwrap();
    assert_eq!(v["graph"]["nodes"].as_array().unwrap().len(), 2);
    assert!(v["markers"]["labyrinthe.entrance"].is_array());
    let (v, _) = r
        .call("proc_village", json!({"zone": z, "radius": 50, "seed": 9}))
        .unwrap();
    assert!(v["markers"]["village.center"].is_array());
    let (v, _) = r
        .call(
            "proc_rivers_roads",
            json!({"zone": z, "roads": [["village.center", "labyrinthe.entrance"]]}),
        )
        .unwrap();
    assert_eq!(
        v["reports"][3]["details"]["roads"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (v, _) = r
        .call(
            "proc_forest",
            json!({"zone": z, "essence": "conifer", "density": 0.5, "clearings": 2}),
        )
        .unwrap();
    let fp = v["fingerprint"].as_str().unwrap().to_owned();
    let (v, _) = r
        .call(
            "proc_caves",
            json!({"zone": z, "count": 1, "branches": 1, "length": 80}),
        )
        .unwrap();
    assert!(v["reports"][5]["details"]["tunnels"].as_u64().unwrap() >= 2);
    // Ajouter un nœud ne change pas les précédents : la forêt est la même qu'avant ?
    // (non : les grottes modifient le terrain après la forêt, mais les plantes restent)
    assert_ne!(v["fingerprint"].as_str().unwrap(), fp);

    // Repère inconnu : message lisible avec les repères existants.
    let err = r
        .call(
            "proc_rivers_roads",
            json!({"zone": z, "id": "r2", "roads": [["chateau", "village.center"]]}),
        )
        .unwrap_err();
    assert!(
        err.contains("chateau") && err.contains("village.center"),
        "{err}"
    );
    // Remplacer un nœud : confirmation.
    let err = r
        .call("proc_maze", json!({"zone": z, "width": 12, "height": 12}))
        .unwrap_err();
    assert!(err.contains("confirm"), "{err}");
    r.call(
        "proc_maze",
        json!({"zone": z, "width": 12, "height": 12, "confirm": true}),
    )
    .unwrap();

    // Niveau 2D seul dans une autre zone.
    let (v, png) = r
        .call(
            "proc_level_2d",
            json!({"zone": "niveau2d", "kind": "platformer", "width": 80, "height": 20, "seed": 4}),
        )
        .unwrap();
    assert!(png.is_some());
    assert_eq!(v["reports"][0]["details"]["kind"], "platformer");
    assert!(r.assets.join("semis/niveau2d/tileset.png").exists());
    assert_eq!(r.names("semis niveau2d / niveau").len(), 1);

    // Erreurs lisibles.
    let err = r
        .call("proc_maze", json!({"zone": "x", "width": 900}))
        .unwrap_err();
    assert!(err.contains("2 à 200"), "{err}");
    let err = r.call("proc_caves", json!({"zone": "vide"})).unwrap_err();
    assert!(err.contains("terrain est nécessaire"), "{err}");
    let err = r
        .call("proc_graph_run", json!({"zone": "../x", "text": "île"}))
        .unwrap_err();
    assert!(err.contains("refusée"), "{err}");
}
