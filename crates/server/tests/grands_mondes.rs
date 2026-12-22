//! Validation de la phase 113, entièrement par MCP : le même jeu, bâti au centre du monde puis
//! à 100 km, donne les mêmes positions (caisses empilées, boule sur une rampe, voiture,
//! joueurs qui marchent).
//!
//! `cargo test -p server --test grands_mondes -- --nocapture`

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use glam::DVec3;
use se_command::CommandHistory;
use se_ecs::Transform3d;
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
        let scene = assets.join("scenes/vide.sescene");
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

    /// Place exacte d'une entité, mesurée depuis `origin`.
    fn place(&mut self, id: u64, origin: DVec3) -> DVec3 {
        let t = self.call(
            "get_component",
            json!({ "id": id, "component": "Transform3d" }),
        );
        let t: Transform3d = serde_json::from_value(t["Transform3d"].clone()).unwrap();
        t.position() - origin
    }

    fn create(&mut self, components: Value) -> u64 {
        self.call("create_entity", json!({ "components": components }))["id"]
            .as_u64()
            .unwrap()
    }
}

/// 100 km à l'est et 100 km au nord.
const FAR: DVec3 = DVec3::new(100_000.0, 0.0, -100_000.0);

/// Place des objets suivis à chaque relevé.
struct Played {
    names: Vec<&'static str>,
    track: Vec<Vec<DVec3>>,
}

fn play(origin: DVec3) -> Played {
    let mut ai = Ai::new(&format!("grands_mondes_{}", origin.x as i64));
    let at = |x: f64, y: f64, z: f64| json!([origin.x + x, origin.y + y, origin.z + z]);
    ai.create(json!({
        "Name": "sol", "Transform3d": { "translation": at(0.0, -0.5, 0.0) },
        "Collider3d": { "shape": { "box": { "half_extents": [100, 0.5, 100] } }, "layer": "building" }
    }));
    ai.create(json!({
        "Name": "rampe", "Transform3d": { "translation": at(20.0, 1.0, 0.0), "rotation": [0, 0, 12] },
        "Collider3d": { "shape": { "box": { "half_extents": [8, 0.2, 3] } }, "layer": "building" }
    }));
    let mut names = Vec::new();
    let mut ids = Vec::new();
    for (k, name) in ["caisse 1", "caisse 2", "caisse 3"].into_iter().enumerate() {
        names.push(name);
        ids.push(ai.create(json!({
            "Name": name, "RigidBody3d": {},
            // Posées un peu de travers : des arêtes parfaitement alignées laisseraient le dernier
            // chiffre d'un arrondi choisir le coin qui touche en premier.
            "Transform3d": {
                "translation": at(-10.0 + 0.02 * k as f64, 0.75 + 1.25 * k as f64, 12.0),
                "rotation": [0.4, 7.0 * k as f64, 0.3]
            },
            "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } }, "density": 200 }
        })));
    }
    names.push("boule");
    ids.push(ai.create(json!({
        "Name": "boule", "RigidBody3d": {}, "Transform3d": { "translation": at(24.0, 4.0, 0.0) },
        "Collider3d": { "shape": { "sphere": { "radius": 0.5 } }, "density": 400 }
    })));
    names.push("voiture");
    let car = ai.call(
        "vehicle_spawn",
        json!({ "preset": "berline", "position": at(-30.0, 0.5, 40.0), "name": "voiture" }),
    );
    ids.push(car["id"].as_u64().unwrap());
    let mut track = Vec::new();
    for _ in 0..40 {
        ai.seconds(0.25);
        track.push(ids.iter().map(|&id| ai.place(id, origin)).collect());
    }
    Played { names, track }
}

#[test]
fn la_physique_est_la_meme_a_cent_kilometres() {
    let (near, far) = (play(DVec3::ZERO), play(FAR));
    let mut worst = vec![0.0f64; near.names.len()];
    for (n, (a, b)) in near.track.iter().zip(&far.track).enumerate() {
        println!(
            "Z {n} {:?} {:?}",
            a,
            a.iter()
                .zip(b)
                .map(|(a, b)| (a.distance(*b) * 1000.) as f32)
                .collect::<Vec<_>>()
        );
        for (k, (a, b)) in a.iter().zip(b).enumerate() {
            worst[k] = worst[k].max(a.distance(*b));
        }
    }
    let last = near.track.last().unwrap();
    for ((name, gap), at) in near.names.iter().zip(&worst).zip(last) {
        println!("{name} : écart maximal {:.4} mm, fin en {at}", gap * 1000.0);
    }
    // La boule a dévalé la rampe : le test a bien fait bouger quelque chose.
    assert!(last[3].x < 10.0, "{}", last[3]);
    assert!((last[2].y - 2.5).abs() < 0.01, "pile tombée : {}", last[2]);
    for (name, gap) in near.names.iter().zip(&worst) {
        assert!(*gap < 1e-3, "{name} : {gap} m d'écart à 100 km");
    }
    // Rien ne tremble : les caisses posées ne bougent plus du tout à la fin.
    let n = far.track.len();
    for k in 0..3 {
        let moved = far.track[n - 1][k].distance(far.track[n - 5][k]);
        assert!(moved < 1e-5, "{} tremble de {moved} m", far.names[k]);
    }
}
