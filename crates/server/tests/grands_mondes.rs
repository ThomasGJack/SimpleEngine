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
        let t = self.call("get_component", json!({ "id": id, "name": "Transform3d" }));
        let t: Transform3d = serde_json::from_value(t).unwrap();
        t.position() - origin
    }

    fn create(&mut self, components: Value) -> u64 {
        self.call("create_entity", json!({ "components": components }))["id"]
            .as_u64()
            .unwrap()
    }
}

/// 100 km à l'est et 100 km au nord, un nombre entier de fois la distance (1 024 m) où les
/// rafales de vent se répètent : le même temps qu'au centre.
const FAR: DVec3 = DVec3::new(100_352.0, 0.0, -100_352.0);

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
    for (a, b) in near.track.iter().zip(&far.track) {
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

/// Eau, bateau, avion, ballon de gaz, vitre brisée, habitant et troupeau, posés par MCP.
fn live(origin: DVec3) -> (Played, Vec<Value>) {
    let mut ai = Ai::new(&format!("monde_vivant_{}", origin.x as i64));
    let at = |x: f64, y: f64, z: f64| json!([origin.x + x, origin.y + y, origin.z + z]);
    ai.create(json!({
        "Name": "sol", "Transform3d": { "translation": at(0.0, -0.5, 0.0) },
        "Collider3d": { "shape": { "box": { "half_extents": [100, 0.5, 100] } }, "layer": "building" }
    }));
    ai.create(json!({
        "Name": "fond du lac", "Transform3d": { "translation": at(300.0, -6.5, 0.0) },
        "Collider3d": { "shape": { "box": { "half_extents": [100, 0.5, 100] } }, "layer": "building" }
    }));
    ai.call(
        "liquid_surface",
        json!({ "name": "lac", "position": at(300.0, 0.0, 0.0), "size": [200, 200], "depth": 6,
                "wave_height": 0.4, "flow": [0.6, 0.2] }),
    );
    let mut names = Vec::new();
    let mut ids = Vec::new();
    let mut follow = |name, id: u64| {
        names.push(name);
        ids.push(id);
    };
    follow(
        "caisse qui flotte",
        ai.create(json!({
            "Name": "bois", "RigidBody3d": {},
            "Transform3d": { "translation": at(290.0, 1.0, 3.0), "rotation": [10, 20, 5] },
            "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.3, 0.8] } }, "density": 600 }
        })),
    );
    let ballon = ai.call(
        "gas_volume",
        json!({ "name": "ballon", "kind": "balloon", "gas": "hélium", "position": at(3.0, 1.0, 0.0) }),
    );
    follow("ballon", ballon["id"].as_u64().unwrap());
    let tank = ai.call(
        "gas_volume",
        json!({ "name": "bouteille", "kind": "tank", "position": at(-8.0, 0.6, -5.0), "movable": true }),
    );
    let tank = tank["id"].as_u64().unwrap();
    ai.call("gas_link", json!({ "from": tank, "diameter": 0.02 }));
    follow("bouteille percée", tank);
    for (name, kind, place, bot) in [
        ("bateau", "boat", at(320.0, 0.0, 10.0), true),
        // Sans pilote : le robot tire le manche par à-coups, et 0,1 mrad au bord de son seuil
        // avance ou retarde un coup d'un tick, soit 13 cm. Le vol lui-même se compare au millimètre.
        ("avion", "plane", at(0.0, 80.0, 60.0), false),
        ("moto", "moto", at(30.0, 0.0, 30.0), true),
    ] {
        let v = ai.call(
            "vehicle_spawn",
            json!({ "kind": kind, "position": place, "name": name, "bot": bot }),
        );
        let id = v["id"].as_u64().unwrap();
        follow(name, id);
        if !bot {
            continue;
        }
        // Un robot tire ses points au hasard selon l'endroit où il naît : ici, le même but.
        let goal = |x: f64, z: f64| json!([origin.x + x, origin.z + z]);
        ai.call(
            "set_component",
            json!({ "id": id, "name": "VehicleAi", "value": {
                "rng": 7, "area_min": goal(-90.0, -90.0), "area_max": goal(90.0, 90.0),
                "target": goal(-60.0, -70.0), "cruise_altitude": 100.0
            } }),
        );
    }
    let pane = ai.call(
        "destruction_object",
        json!({ "kind": "pane", "name": "vitre", "position": at(0.0, 0.0, -20.0), "size": [2, 2, 0.01] }),
    );
    let pane = pane["id"].as_u64().unwrap();
    ai.call(
        "season_set",
        json!({ "climate": "boreal", "month": 5, "year_minutes": 5 }),
    );
    let herd = ai.call(
        "animals_add",
        json!({ "species": "deer", "count": 12, "x": origin.x + 40.0, "z": origin.z - 40.0 }),
    );
    ai.call(
        "plants_create",
        json!({ "kind": "meadow", "width": 100, "x": origin.x, "z": origin.z }),
    );
    let mut track = Vec::new();
    for n in 0..40 {
        if n == 8 {
            ai.call("destruction_hit", json!({ "id": pane }));
        }
        ai.seconds(0.25);
        track.push(ids.iter().map(|&id| ai.place(id, origin)).collect());
    }
    let states = vec![
        ai.call("season_state", json!({})),
        ai.call("animals_state", json!({ "entity": herd["entity"] })),
    ];
    (Played { names, track }, states)
}

#[test]
fn le_monde_vivant_est_le_meme_a_cent_kilometres() {
    let ((near, a), (far, b)) = (live(DVec3::ZERO), live(FAR));
    let mut worst = vec![(0.0f64, 0usize); near.names.len()];
    for (n, (a, b)) in near.track.iter().zip(&far.track).enumerate() {
        for (k, (a, b)) in a.iter().zip(b).enumerate() {
            // Une bouteille qui rebondit et roule sous son jet est chaotique : au centre même,
            // la poser 4 µm plus loin change sa fin de 60 cm. Elle se compare avant de rouler.
            if near.names[k] == "bouteille percée" && n >= 4 {
                continue;
            }
            let gap = a.distance(*b);
            if gap > worst[k].0 {
                worst[k] = (gap, n);
            }
        }
    }
    let last = near.track.last().unwrap();
    for ((name, (gap, n)), at) in near.names.iter().zip(&worst).zip(last) {
        println!(
            "{name} : écart maximal {:.3} mm au relevé {n}, fin en {at}",
            gap * 1000.0
        );
    }
    // Les saisons et le troupeau disent la même chose aux deux endroits.
    let (mut a, mut b) = (a, b);
    for (state, origin) in [(&mut a[1], DVec3::ZERO), (&mut b[1], FAR)] {
        let position = &mut state["result"]["groups"][0]["position"];
        for (value, shift) in position
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .zip(origin.to_array())
        {
            *value = json!(((value.as_f64().unwrap() - shift) * 10.0).round());
        }
    }
    assert_eq!(a[0], b[0]);
    assert_eq!(a[1], b[1]);
    for (name, (gap, _)) in near.names.iter().zip(&worst) {
        assert!(*gap < 0.01, "{name} : {gap} m d'écart à 100 km");
    }
}

/// Un immeuble de trois étages perd un poteau : ce qui tombe, ce qui casse et ce qui tient.
fn collapse(origin: DVec3) -> Value {
    let mut ai = Ai::new(&format!("effondrement_{}", origin.x as i64));
    let at = |x: f64, y: f64, z: f64| json!([origin.x + x, origin.y + y, origin.z + z]);
    ai.create(json!({
        "Name": "sol", "Transform3d": { "translation": at(0.0, -0.5, 0.0) },
        "Collider3d": { "shape": { "box": { "half_extents": [100, 0.5, 100] } }, "layer": "building" }
    }));
    let tower = ai.call(
        "structure_object",
        json!({ "kind": "building", "position": at(3.3, 0.0, -7.7), "yaw": 30, "floors": 3 }),
    );
    let post = tower["parts"][0]["id"].as_u64().or(tower["id"].as_u64());
    ai.seconds(1.0);
    let before = ai.call("structure_state", json!({}));
    let hit = json!({ "id": post.unwrap(), "mass": 2000, "speed": 40 });
    ai.call("destruction_hit", hit);
    ai.seconds(4.0);
    let after = ai.call("structure_state", json!({}));
    assert_eq!(
        before["totals"]["fallen"], 0,
        "l'immeuble tombe tout seul : {before}"
    );
    after
}

#[test]
fn un_immeuble_s_effondre_pareil_a_cent_kilometres() {
    let ids = |state: &Value| -> Vec<u64> {
        let fallen = state["fallen"].as_array().unwrap();
        fallen.iter().map(|id| id.as_u64().unwrap()).collect()
    };
    let (near, far) = (ids(&collapse(DVec3::ZERO)), ids(&collapse(FAR)));
    println!("tombés : {near:?} au centre, {far:?} à 100 km");
    assert!(near.len() > 5, "rien ne tombe : {near:?}");
    // Un débris qui rebondit frôle ou touche une poutre voisine : le gros de la chute, lui,
    // est le même.
    let only = |a: &[u64], b: &[u64]| a.iter().filter(|id| !b.contains(id)).count();
    let differ = only(&near, &far) + only(&far, &near);
    assert!(differ <= 4, "{differ} éléments de différence");
}
