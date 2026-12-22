//! Critère de la phase 119, entièrement par MCP : un mur se brise en 200 morceaux devant
//! 10 vrais clients, chacun reste sous 20 Ko/s et voit chaque morceau à sa place.
//!
//! `cargo test -p server --test mur_200_morceaux -- --nocapture`

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use glam::Vec3;
use se_command::CommandHistory;
use se_core::Engine;
use se_destruction::{DestructionReceiver, RubbleShards, SoftShape};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, NetId, ServerConfig};
use se_physics::Physics3d;
use serde_json::{Value, json};
use server::GameServer;

const PLAYERS: usize = 10;
/// 20 Ko/s.
const LIMIT: u32 = 20 * 1024;

struct Table {
    game: GameServer,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Table {
    fn new() -> Self {
        let assets = std::env::temp_dir().join(format!("se_mur200_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(assets.join("scenes")).unwrap();
        let scene = assets.join("scenes/mur.sescene");
        std::fs::write(
            &scene,
            r#"{ "version": 2, "entities": [ { "components": { "Name": "sol",
              "Transform3d": { "translation": [0, -0.5, 0] },
              "Collider3d": { "shape": { "box": { "half_extents": [60, 0.5, 60] } } } } } ] }"#,
        )
        .unwrap();
        let config = ServerConfig {
            bind: [127, 0, 0, 1].into(),
            port: 0,
            slots: 16,
            scene: Some(scene),
            player_model: Some("models/avatar.glb".into()),
            character: Some(json!({})),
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

    fn call(&mut self, tool: &str, args: Value) -> Value {
        let (request, mut reply) = McpRequest::new("ia", tool, args);
        let mut context = ToolContext {
            engine: &mut self.game.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.assets,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut context, request);
        let content = reply.try_recv().unwrap();
        match content
            .unwrap_or_else(|e| panic!("{tool} : {e}"))
            .into_iter()
            .next()
        {
            Some(ToolContent::Json(v)) => v,
            Some(ToolContent::Text(t)) => serde_json::from_str(&t).unwrap_or(Value::String(t)),
            _ => Value::Null,
        }
    }
}

struct Screen {
    net: NetClient,
    engine: Engine,
    receiver: DestructionReceiver,
}

impl Screen {
    fn new(port: u16, name: usize) -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_physics::register_physics_components(&mut engine.registry).unwrap();
        se_destruction::register_destruction_components(&mut engine.registry).unwrap();
        engine.world.insert_resource(Physics3d::default());
        let to = ([127, 0, 0, 1], port).into();
        Self {
            net: NetClient::connect(ClientOptions::new(to, format!("joueur {name}"))).unwrap(),
            engine,
            receiver: DestructionReceiver::default(),
        }
    }

    fn frame(&mut self, dt: Duration) {
        self.net.update(dt, MoveInput::default());
        self.net
            .sync_world(&mut self.engine.world, &self.engine.registry);
        self.receiver
            .update(&mut self.net, &mut self.engine.world, dt.as_secs_f32());
    }
}

/// Fait vivre le serveur et les clients pendant `seconds` du temps du serveur : les clients ne
/// le devancent pas, même si une version de débogage calcule moins vite que 20 Hz. Renvoie le
/// plus gros débit d'un joueur sur une seconde.
fn live(table: &mut Table, screens: &mut [Screen], seconds: f32) -> u32 {
    let first = table.game.net.tick();
    let ticks = (seconds * 20.0) as u32;
    let step = Duration::from_millis(50);
    let limit = Instant::now() + Duration::from_secs(60);
    let (mut last, mut shown) = (Instant::now(), Duration::ZERO);
    let mut most = 0;
    loop {
        table.game.poll();
        let done = table.game.net.tick() - first;
        let now = Instant::now();
        let dt = (now - last).min((step * (done + 1)).saturating_sub(shown));
        last = now;
        shown += dt;
        for s in screens.iter_mut() {
            s.frame(dt);
        }
        for v in table.game.net.viewer_stats(&table.game.engine.world) {
            most = most.max(v.bytes_per_sec);
        }
        if done >= ticks {
            return most;
        }
        assert!(
            now < limit,
            "le serveur n'avance plus : {done} ticks sur {ticks}"
        );
        std::thread::sleep(Duration::from_millis(4));
    }
}

/// Écart moyen et plus grand entre les morceaux du serveur et ceux de chaque client.
fn gaps(table: &mut Table, screens: &mut [Screen]) -> (f32, f32, usize) {
    let mut query = table.game.engine.world.query::<(&NetId, &RubbleShards)>();
    let (id, truth) = query
        .iter(&table.game.engine.world)
        .map(|(i, s)| (i.0, s.clone()))
        .next()
        .unwrap();
    let (mut sum, mut most, mut n) = (0.0, 0.0_f32, 0);
    for s in screens {
        let entity = s.net.mirror_entity(id).unwrap();
        let seen = s.engine.world.get::<RubbleShards>(entity).unwrap();
        assert_eq!(seen.gone, truth.gone);
        for a in &truth.loose {
            let Some(b) = seen.loose.iter().find(|b| b.shard == a.shard) else {
                most = f32::MAX;
                continue;
            };
            let d = a.position.distance(b.position);
            sum += d;
            most = most.max(d);
            n += 1;
        }
    }
    (sum / n.max(1) as f32, most, n)
}

#[test]
fn un_mur_en_200_morceaux_devant_10_joueurs_reste_sous_20_ko_par_seconde() {
    let mut table = Table::new();
    let port = table.game.net.local_addr().unwrap().port();
    let mut screens: Vec<Screen> = (0..PLAYERS).map(|i| Screen::new(port, i)).collect();
    let wall = table.call(
        "destruction_object",
        json!({ "kind": "wall", "position": [0, 0, -6], "size": [5, 3, 0.2],
                "material": "brique", "pieces": 200, "anchors": "none" }),
    );
    let id = wall["id"].clone();
    println!("mur : {}", wall["state"]);
    live(&mut table, &mut screens, 3.0);
    assert!(
        screens
            .iter()
            .all(|s| *s.net.state() == ClientState::Connected),
        "tous les clients ne sont pas entrés"
    );
    let quiet = live(&mut table, &mut screens, 1.5);

    let hit = table.call(
        "destruction_hit",
        json!({ "id": id, "mass": 300, "speed": 15 }),
    );
    assert_eq!(hit["breaks"], json!(true), "{hit}");
    // Pendant la chute : ce que chaque joueur voit suit la réalité.
    let mut peak = live(&mut table, &mut screens, 0.25);
    let (mut worst, mut seen) = (0.0_f32, 0);
    for _ in 0..7 {
        peak = peak.max(live(&mut table, &mut screens, 0.2));
        let (mean, _, n) = gaps(&mut table, &mut screens);
        (worst, seen) = (worst.max(mean), n);
    }
    println!("en chute : écart moyen {worst:.3} m au pire, {seen} morceaux vus");
    assert!(seen >= 199 * PLAYERS, "{seen} morceaux vus");
    assert!(worst < 0.12, "les morceaux vus sont ailleurs : {worst} m");
    peak = peak.max(live(&mut table, &mut screens, 7.0));
    let state = table.call("destruction_state", json!({ "id": id }));
    let line = &state["broken"][0];
    println!("après : {line}");
    println!(
        "débit par joueur : {:.1} Ko/s avant, {:.1} Ko/s au plus fort",
        quiet as f32 / 1024.0,
        peak as f32 / 1024.0
    );
    assert_eq!(line["pieces"], json!(200));
    assert_eq!(line["loose"], json!(200));
    assert!(peak < LIMIT, "{peak} octets/s");
    let (mean, most, _) = gaps(&mut table, &mut screens);
    println!("posés : écart moyen {mean:.4} m, plus grand {most:.4} m");
    assert!(mean < 0.01 && most < 0.1, "{mean} / {most}");

    // Un joueur arrivé après la casse voit les mêmes ruines.
    screens.push(Screen::new(port, 99));
    let late = live(&mut table, &mut screens, 3.0);
    let (_, most, _) = gaps(&mut table, &mut screens);
    assert!(most < 0.1 && late < LIMIT, "{most} m, {late} octets/s");

    // Réparé : plus aucun morceau, chez personne.
    table.call("destruction_object", json!({ "id": id, "repair": true }));
    live(&mut table, &mut screens, 1.0);
    for s in &mut screens {
        let mut query = s.engine.world.query::<&RubbleShards>();
        assert_eq!(query.iter(&s.engine.world).count(), 0);
    }
}

#[test]
fn un_corps_mou_est_vu_a_sa_place_et_a_sa_forme() {
    let mut table = Table::new();
    let port = table.game.net.local_addr().unwrap().port();
    let mut screens: Vec<Screen> = (0..2).map(|i| Screen::new(port, i)).collect();
    live(&mut table, &mut screens, 1.5);
    let ball = table.call(
        "soft_body",
        json!({ "shape": "ball", "size": [0.8, 0.8, 0.8], "position": [0, 3, -4],
                "young": 0.05, "density": 200 }),
    );
    println!("boule : {ball}");
    let peak = live(&mut table, &mut screens, 8.0);
    let mut query = table.game.engine.world.query::<(&NetId, &SoftShape)>();
    let (id, truth) = query
        .iter(&table.game.engine.world)
        .map(|(i, s)| (i.0, s.clone()))
        .next()
        .unwrap();
    let floor = |s: &SoftShape| s.points.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    println!("débit {peak} octets/s, posée à {}", floor(&truth));
    for s in &screens {
        let entity = s.net.mirror_entity(id).unwrap();
        let seen = s.engine.world.get::<SoftShape>(entity).unwrap();
        let center = |s: &SoftShape| s.points.iter().sum::<Vec3>() / s.points.len() as f32;
        let gap = center(seen).distance(center(&truth));
        assert!(gap < 0.05, "{gap} m");
        assert!((floor(seen) - floor(&truth)).abs() < 0.03);
    }
    assert!(peak < LIMIT);
}
