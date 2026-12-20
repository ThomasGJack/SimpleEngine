//! Phase 27 pilotée par l'IA : par MCP seulement, l'IA découpe une grande scène en carte
//! streamée, place une source qui la parcourt, ajoute un intérieur lié à une porte, crée une
//! instance de donjon, vérifie l'état (et une vue de dessus PNG), puis annule.

#![allow(clippy::unwrap_used)]

use std::fmt::Write as _;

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
            std::env::temp_dir().join(format!("se_world_mcp_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(&assets).unwrap();
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets: assets.canonicalize().unwrap(),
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

    fn json(&mut self, tool: &str, args: Value) -> Value {
        json_of(&self.ok(tool, args))
    }
}

fn json_of(content: &[ToolContent]) -> Value {
    content
        .iter()
        .find_map(|c| match c {
            ToolContent::Text(t) => serde_json::from_str(t).ok(),
            ToolContent::Json(v) => Some(v.clone()),
            ToolContent::Png(_) => None,
        })
        .unwrap()
}

/// Scène `size` × `size` m avec `n` entités réparties en grille + une entité sans position.
fn write_scene(path: &std::path::Path, size: f32, n: u32, prefix: &str) {
    let side = f64::from(n).sqrt().ceil() as u32;
    let mut text = String::from("{\"version\": 1, \"entities\": [\n");
    for i in 0..n {
        let x = (i % side) as f32 / side as f32 * size + 3.0;
        let z = (i / side) as f32 / side as f32 * size + 3.0;
        writeln!(
            text,
            "{{\"components\": {{\"Name\": \"{prefix}_{i}\", \"Transform3d\": {{\"translation\": [{x}, 0, {z}], \"rotation\": [0, 0, 0], \"scale\": [1, 1, 1]}}}}}},"
        )
        .unwrap();
    }
    text.push_str("{\"components\": {\"Name\": \"meteo\"}}\n]}\n");
    std::fs::write(path, text).unwrap();
}

fn space(status: &Value, map: u64, instance: u64) -> Option<&Value> {
    status["spaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["map"] == map && s["instance"] == instance)
}

#[test]
fn ai_streams_a_world_through_mcp() {
    let mut h = Harness::new("stream");
    write_scene(&h.assets.join("ville.sescene"), 1500.0, 3600, "batiment");

    // 1. Découpage + ouverture.
    let part = h.json(
        "world_partition",
        json!({ "scene": "ville.sescene", "name": "ville", "tile_size": 125 }),
    );
    println!("world_partition : {part}");
    assert_eq!(part["tiles"], 144);
    assert_eq!(part["streamed_entities"], 3600);
    assert_eq!(part["global_entities"], 1);
    assert!(h.assets.join("worlds/ville/ville.seworld").exists());
    // Écraser sans confirmation : refusé.
    let err = h
        .call(
            "world_partition",
            json!({ "scene": "ville.sescene", "name": "ville", "tile_size": 125 }),
        )
        .unwrap_err();
    assert!(err.contains("confirm"), "{err}");

    // 2. Source de l'IA + chargement initial.
    h.ok(
        "world_set_source",
        json!({ "name": "camera_ia", "position": [100, 100] }),
    );
    let status = h.json("world_status", json!({ "settle_secs": 10 }));
    assert_eq!(status["settled"], true);
    let loaded0 = space(&status, 1, 0).unwrap()["tiles_loaded"]
        .as_u64()
        .unwrap();
    assert!(loaded0 >= 4, "tuiles chargées : {loaded0}");

    // 3. Intérieur lié à une porte, sur le trajet.
    std::fs::write(
        h.assets.join("maison.sescene"),
        r#"{"version": 1, "entities": [
            {"components": {"Name": "table", "Transform3d": {"translation": [2, 0, 3], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}},
            {"components": {"Name": "lit", "Transform3d": {"translation": [5, 0, 1], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}}
        ]}"#,
    )
    .unwrap();
    let interior = h.json(
        "world_add_interior",
        json!({ "name": "maison", "scene": "maison.sescene", "door": [700, 700], "spawn": [1, 0, 1], "preload_radius": 50 }),
    );
    assert_eq!(interior["interior_id"], 1);

    // 4. La source traverse la carte en diagonale à 25 m/s (pas fixe 20 Hz).
    h.ok("pause", json!({}));
    let mut saw_interior = false;
    let mut pos = 100.0_f32;
    while pos < 1300.0 {
        pos += 25.0 * 0.25;
        h.ok(
            "world_set_source",
            json!({ "name": "camera_ia", "position": [pos, pos] }),
        );
        h.ok("step", json!({ "n": 5 }));
        // 5 ticks = 0,25 s de jeu : on laisse un peu de temps réel aux fils de chargement
        // (`step` enchaîne les ticks sans attendre).
        std::thread::sleep(std::time::Duration::from_millis(40));
        if (pos - 700.0).abs() < 20.0 {
            let st = h.json("world_status", json!({}));
            let loaded = &space(&st, 1, 0).unwrap()["interiors_loaded"];
            saw_interior |= loaded.as_array().unwrap().iter().any(|n| n == "maison");
        }
    }
    assert!(
        saw_interior,
        "l'intérieur n'a pas été préchargé près de la porte"
    );
    let content = h.ok(
        "world_status",
        json!({ "preview": true, "preview_size": 768 }),
    );
    let status = json_of(&content);
    println!(
        "après traversée : {}",
        content
            .iter()
            .find_map(|c| match c {
                ToolContent::Text(t) if !t.starts_with('{') => Some(t.clone()),
                _ => None,
            })
            .unwrap()
    );
    assert_eq!(status["holes"], 0, "trous : {status}");
    assert!(
        status["errors"].as_array().unwrap().is_empty(),
        "{}",
        status["errors"]
    );
    let png = content
        .iter()
        .find_map(|c| match c {
            ToolContent::Png(p) => Some(p.clone()),
            _ => None,
        })
        .unwrap();
    assert!(png.starts_with(b"\x89PNG"));
    let shared = std::path::Path::new("/mnt/project-files/phase27/");
    if shared.exists() {
        std::fs::write(shared.join("phase27_mcp_world_status.png"), &png).unwrap();
        println!("capture MCP copiée dans /mnt/project-files/phase27/phase27_mcp_world_status.png");
    }
    std::fs::write(
        std::env::temp_dir().join("phase27_mcp_world_status.png"),
        &png,
    )
    .unwrap();

    // 5. Instance de donjon (deuxième carte, non ouverte en monde ouvert).
    write_scene(&h.assets.join("donjon.sescene"), 200.0, 100, "salle");
    h.ok(
        "world_partition",
        json!({ "scene": "donjon.sescene", "name": "donjon", "tile_size": 50, "map_id": 2, "open": false }),
    );
    let inst = h.json(
        "world_create_instance",
        json!({ "template": "donjon", "template_world": "worlds/donjon/donjon.seworld", "entrance": [10, 10] }),
    );
    let instance = inst["instance"].as_u64().unwrap();
    assert!(instance >= 1);
    let inst2 = h.json(
        "world_create_instance",
        json!({ "template": "donjon", "name": "groupe_b" }),
    );
    assert_ne!(
        inst2["instance"], inst["instance"],
        "deux instances isolées"
    );
    h.ok(
        "world_set_source",
        json!({ "name": "groupe_a", "position": [10, 10], "map": "2", "instance": instance }),
    );
    h.ok("step", json!({ "n": 40 }));
    let st = h.json("world_status", json!({ "settle_secs": 5 }));
    let dungeon = space(&st, 2, instance).unwrap();
    assert!(dungeon["tiles_loaded"].as_u64().unwrap() >= 1, "{dungeon}");
    let maps = h.json("world_list_maps", json!({}));
    println!("world_list_maps : {maps}");
    assert!(maps["files"].as_array().unwrap().len() >= 2);

    // 6. Annulations : la deuxième instance puis la source du donjon disparaissent.
    h.ok("undo", json!({})); // source groupe_a
    h.ok("undo", json!({})); // instance groupe_b
    h.ok("step", json!({ "n": 2 }));
    let st = h.json("world_status", json!({}));
    let instances: Vec<u64> = st["spaces"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["instance"] != 0)
        .map(|s| s["instance"].as_u64().unwrap())
        .collect();
    assert_eq!(
        instances,
        vec![instance],
        "l'instance annulée doit être détruite"
    );
    assert!(
        !st["sources"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["instance"] == instance),
        "source annulée encore active"
    );
    // Journal IA : chaque appel est noté.
    assert!(h.log.entries().any(|e| e.tool == "world_partition"));
}
