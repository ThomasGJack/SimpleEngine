//! Validation de la phase 114, entièrement par MCP : une caisse posée sur un terrain bloque un
//! joueur, arrête une balle, puis une voiture la pousse. Phase 150 : le même serveur compare
//! sa physique aux formules avec les vrais matériaux.
//!
//! `cargo test -p server --test un_seul_monde -- --nocapture`

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use se_command::CommandHistory;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_net::ServerConfig;
use serde_json::{Map, Value, json};
use server::GameServer;

struct Ai {
    game: GameServer,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Ai {
    fn new(name: &str) -> Self {
        let assets = std::env::temp_dir().join(format!("se_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(assets.join("scenes")).unwrap();
        let scene = assets.join("scenes/champ.sescene");
        std::fs::write(&scene, r#"{ "version": 2, "entities": [] }"#).unwrap();
        let config = ServerConfig {
            bind: [127, 0, 0, 1].into(),
            port: 0,
            scene: Some(scene),
            player_model: Some("models/avatar.glb".into()),
            character: Some(json!({})),
            bot_area: glam::Vec2::splat(8.0),
            ..ServerConfig::default()
        };
        Self {
            game: GameServer::new(&config).unwrap(),
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets,
        }
    }

    /// Un outil MCP, comme l'appellerait une IA.
    fn call(&mut self, tool: &str, args: Value) -> Value {
        let own = server::mcp::server_tool_defs();
        let content = if own.iter().any(|d| d.name == tool) {
            let args: Map<String, Value> = args.as_object().cloned().unwrap_or_default();
            server::mcp::call(&mut self.game, tool, &args).map(|(content, _)| content)
        } else {
            let (request, mut reply) = McpRequest::new("ia", tool, args);
            let mut context = ToolContext {
                engine: &mut self.game.engine,
                history: &mut self.history,
                run: &mut self.run,
                log: &mut self.log,
                assets_root: Path::new(&self.assets),
                screenshot: None,
                asset_server: None,
            };
            handle_request(&mut context, request);
            reply.try_recv().unwrap()
        };
        let content = content.unwrap_or_else(|e| panic!("{tool} : {e}"));
        match content.into_iter().next() {
            Some(ToolContent::Json(v)) => v,
            Some(ToolContent::Text(t)) => serde_json::from_str(&t).unwrap_or(Value::String(t)),
            _ => Value::Null,
        }
    }

    fn seconds(&mut self, seconds: f32) {
        for _ in 0..(seconds * 20.0) as u32 {
            self.game.tick();
        }
    }

    /// Position d'une entité, [x, y, z].
    fn position(&mut self, id: u64) -> [f64; 3] {
        let t = self.call(
            "get_component",
            json!({ "id": id, "component": "Transform3d" }),
        );
        let at = t.pointer("/Transform3d/translation");
        serde_json::from_value(at.unwrap_or_else(|| panic!("{t}")).clone()).unwrap()
    }
}

#[test]
fn une_caisse_sur_le_terrain_arrete_joueur_balle_et_cede_a_la_voiture() {
    let mut ai = Ai::new("un_seul_monde");
    let t = ai.call(
        "terrain_create",
        json!({ "path": "terrains/champ.seterrain", "recipe": {
            "size": [200, 200], "resolution": 2, "seed": 1, "base_height": 5, "roughness": 0
        }}),
    );
    println!("terrain : {}", t["summary"]);
    ai.call(
        "create_entity",
        json!({ "components": {
            "Name": "champ", "Transform3d": { "translation": [0, 0, 0] }, "Terrain": { "path": "terrains/champ.seterrain" }
        }}),
    );
    let crate_ = ai.call(
        "create_entity",
        json!({ "components": {
            "Name": "caisse",
            "Transform3d": { "translation": [0, 8, -10] },
            "RigidBody3d": {},
            "Collider3d": { "shape": { "box": { "half_extents": [1, 1, 1] } }, "density": 150 }
        }}),
    );
    let crate_id = crate_["id"].as_u64().unwrap();
    ai.seconds(3.0);

    // 1. Posée sur le terrain (rayon lancé à côté pour connaître le sol).
    let ground = ai.call(
        "physics_raycast",
        json!({ "from": [4, 50, -10], "dir": [0, -1, 0], "layers": ["terrain"] }),
    );
    let ground = ground["hit"]["point"][1].as_f64().unwrap();
    let rest = ai.position(crate_id);
    println!("sol à {ground} m, caisse en {rest:?}");
    assert!(
        (rest[1] - 1.0 - ground).abs() < 0.005,
        "{rest:?} / {ground}"
    );

    // 2. Un joueur marche droit dessus : il reste devant.
    ai.call("spawn_bots", json!({ "n": 2 }));
    ai.seconds(0.2);
    let players = ai.call("list_players", json!({}));
    let ids = |key: &str, i: usize| players["players"][i][key].as_u64().unwrap();
    let (walker, target) = (ids("id", 0), ids("id", 1));
    let (walker_entity, target_entity) = (ids("entity_id", 0), ids("entity_id", 1));
    // Repère du réseau : (x, −z).
    ai.call("bot_goto", json!({ "id": walker, "target": [0, 0] }));
    ai.call("bot_goto", json!({ "id": target, "target": [6, 20] }));
    ai.seconds(12.0);
    ai.call("bot_goto", json!({ "id": target, "target": [0, 20] }));
    ai.call("bot_goto", json!({ "id": walker, "target": [0, 20] }));
    ai.seconds(6.0);
    let (blocked, behind) = (ai.position(walker_entity), ai.position(target_entity));
    println!("joueur arrêté en {blocked:?}, l'autre derrière la caisse en {behind:?}");
    let face = rest[2] + 1.0;
    assert!(
        blocked[2] > face + 0.25 && blocked[2] < face + 0.5,
        "{blocked:?}"
    );
    assert!((blocked[1] - ground).abs() < 0.02, "{blocked:?}");
    assert!(behind[2] < -15.0, "{behind:?}");
    let still = ai.position(crate_id);
    assert!(
        (still[2] - rest[2]).abs() < 0.01,
        "caisse déplacée : {still:?}"
    );

    // 3. Il tire sur l'autre : la caisse arrête la balle. Décalé, il le touche.
    let aim = [behind[0], behind[1] + 1.2, behind[2]];
    let stopped = ai.call("combat_fire", json!({ "shooter": walker, "aim": aim }));
    println!("à travers la caisse : {stopped}");
    assert_eq!(stopped["hit"], false, "{stopped}");
    let reason = stopped["reason"].as_str().unwrap();
    assert!(
        reason.contains(&format!("entité de scène {crate_id}")),
        "{reason}"
    );
    ai.call("bot_goto", json!({ "id": walker, "target": [4, 8] }));
    ai.seconds(3.0);
    let free = ai.call("combat_fire", json!({ "shooter": walker, "aim": aim }));
    println!("à découvert : {free}");
    assert_eq!(
        (&free["hit"], &free["target"]),
        (&json!(true), &json!(target))
    );

    // 4. Une voiture la pousse.
    let car = ai.call(
        "vehicle_spawn",
        json!({ "kind": "car", "position": [-12, 0, -10], "yaw": 270 }),
    );
    println!("voiture : {car}");
    let car_id = car["id"].as_u64().unwrap();
    ai.call("vehicle_drive", json!({ "id": car_id, "throttle": 1 }));
    ai.seconds(4.0);
    let (car_at, pushed) = (ai.position(car_id), ai.position(crate_id));
    println!("voiture en {car_at:?}, caisse en {pushed:?}");
    assert!(
        (pushed[0] - rest[0]).abs() > 2.0,
        "caisse pas poussée : {pushed:?}"
    );
    assert!(pushed[1] > ground + 0.9, "caisse enfoncée : {pushed:?}");
}

/// Phase 150 : chêne sur chêne, acier sur glace, caoutchouc sur béton, avec les valeurs de la
/// bibliothèque de matériaux.
#[test]
fn la_physique_suit_les_formules_avec_de_vrais_materiaux() {
    let mut ai = Ai::new("reference");
    for (object, support) in [
        ("chêne", "chêne"),
        ("acier", "glace"),
        ("caoutchouc", "béton"),
    ] {
        let start = std::time::Instant::now();
        let r = ai.call(
            "physics_reference",
            json!({ "object": object, "support": support }),
        );
        println!(
            "{object} sur {support} ({:.1} s) : densité {}, frottement {}, rebond {}",
            start.elapsed().as_secs_f32(),
            r["density"]["value"],
            r["friction"]["value"],
            r["restitution"]["value"]
        );
        for m in r["measures"].as_array().unwrap() {
            println!("  {m}");
        }
        assert_eq!(r["ok"], true, "{object} sur {support}");
        assert_eq!(ai.game.net.tick(), 0, "la partie n'avance pas");
    }
}
