//! Validation de la phase 118 en réseau, réglée et lancée par le MCP :
//! - deux joueurs se percutent de front : chacun voit le même choc et le même résultat que
//!   le serveur, avec 100 ms de latence, et les deux conducteurs sont éjectés ;
//! - 100 voitures réalistes, chocs compris, tiennent dans un tick de 50 ms.

#![allow(clippy::unwrap_used)]

mod common;

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use glam::Vec3;
use se_command::{CommandHistory, EntityId};
use se_ecs::{ComponentRegistry, Transform3d};
use se_mcp::{McpConfig, McpLog, McpServer, RunState};
use se_net::{ClientOptions, LagSettings, MoveInput, NetClient, ServerConfig};
use se_vehicle::controls::drive_input;
use se_vehicle::{
    SimpleGround, Vehicle, VehicleClient, VehicleState, register_vehicle_components,
    vehicle_step_system,
};
use serde_json::{Value, json};
use server::{GameServer, ServerMcp, server_tool_defs};

use common::Ai;

fn game() -> (GameServer, std::net::SocketAddr, String, std::path::PathBuf) {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("server3d.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    let mut game = GameServer::new(&config).unwrap();
    let mut mcp = McpConfig::with_client("claude-code");
    mcp.port = 0;
    let token = mcp.clients[0].token.clone();
    let server = McpServer::start_http_with_tools(mcp, server_tool_defs()).unwrap();
    let addr = server.addr().unwrap();
    let scratch = std::env::temp_dir().join(format!("se_realistes_{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    game.mcp = Some(ServerMcp {
        server,
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets_root: scratch.clone(),
    });
    (game, addr, token, scratch)
}

/// Ce que l'IA dit au test : voitures prêtes, ou mesures finales.
type Told = (&'static str, Value);

#[test]
fn two_players_crash_the_same_way_on_both_screens() {
    let (mut game, mcp, token, scratch) = game();
    let udp = game.net.local_addr().unwrap();
    let mut players: Vec<NetClient> = ["Alice", "Bob"]
        .iter()
        .map(|name| {
            let mut options = ClientOptions::new(udp, *name);
            options.lag = LagSettings {
                latency: Duration::from_millis(50),
                jitter: Duration::from_millis(5),
                loss: 0.0,
            };
            NetClient::connect(options).unwrap()
        })
        .collect();
    let mut registry = ComponentRegistry::with_base_components();
    register_vehicle_components(&mut registry).unwrap();
    let mut mirrors = [se_ecs::world::World::new(), se_ecs::world::World::new()];
    let mut wheels = [VehicleClient::new(), VehicleClient::new()];
    let ground = SimpleGround::flat();

    let (tx, rx) = mpsc::channel::<Told>();
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let ai = thread::spawn(move || {
        let mut ai = Ai::new(mcp, token);
        let start = Instant::now();
        let list = loop {
            let list = ai.call("list_players", json!({}));
            if list["total"] == 2 {
                break list;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "joueurs absents");
            thread::sleep(Duration::from_millis(100));
        };
        // Deux berlines face à face, un peu décalées, à 90 m l'une de l'autre.
        let mut cars = Vec::new();
        for (i, (name, x, z, yaw)) in [("Alice", 0.4, 45.0, 0.0), ("Bob", 0.0, -45.0, 180.0)]
            .into_iter()
            .enumerate()
        {
            let car = ai.call(
                "vehicle_spawn",
                json!({"preset": "berline", "position": [x, 0.0, z], "yaw": yaw,
                       "name": format!("berline {i}")}),
            );
            let player = list["players"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["name"] == name)
                .unwrap();
            let seat = ai.call(
                "vehicle_enter",
                json!({"id": car["id"], "passenger": player["entity_id"]}),
            );
            assert_eq!(seat["seat"], 0, "{seat}");
            cars.push(car["id"].clone());
        }
        tx.send(("prêt", json!(cars))).unwrap();
        done_rx.recv().unwrap();
        for id in cars {
            tx.send(("voiture", ai.call("vehicle_status", json!({ "id": id }))))
                .unwrap();
        }
    });

    let mut last = Instant::now();
    let mut ready: Option<Instant> = None;
    let mut asked = false;
    let mut top = 0.0f32;
    let mut told = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(90);
    while !ai.is_finished() {
        game.poll();
        let now = Instant::now();
        let dt = now - last;
        last = now;
        while let Ok((what, value)) = rx.try_recv() {
            if what == "prêt" {
                ready = Some(now);
            } else {
                told.push(value);
            }
        }
        let since = ready.map_or(0.0, |r| (now - r).as_secs_f32());
        for i in 0..2 {
            // Pleins gaz jusqu'au choc, puis on relâche tout et on attend l'arrêt.
            let input = if (0.5..6.0).contains(&since) {
                drive_input(1, 0, 0)
            } else {
                MoveInput::default()
            };
            players[i].update(dt, input);
            wheels[i].update(&players[i], &ground, dt.as_secs_f32());
            players[i].sync_world(&mut mirrors[i], &registry);
            wheels[i].sync_world(&players[i], &mut mirrors[i], dt.as_secs_f32());
            if let Some(s) = wheels[i].predicted_state() {
                top = top.max(s.ground_speed());
            }
        }
        if since > 14.0 && !asked {
            asked = true;
            done_tx.send(()).unwrap();
        }
        assert!(now < deadline, "test trop long");
        thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    }
    ai.join().unwrap();
    while let Ok((_, value)) = rx.try_recv() {
        told.push(value);
    }
    let _ = std::fs::remove_dir_all(&scratch);

    println!("vitesse au choc : {:.0} km/h", top * 3.6);
    assert!(top > 10.0, "les voitures ont roulé : {top} m/s");
    // Position de chaque voiture sur chaque écran : reçue du serveur pour les deux.
    for (i, status) in told.iter().enumerate() {
        println!("voiture {i} (serveur, MCP) : {status}");
        let p = &status["position"];
        let truth = Vec3::new(
            p[0].as_f64().unwrap() as f32,
            p[1].as_f64().unwrap() as f32,
            p[2].as_f64().unwrap() as f32,
        );
        // Le choc a éjecté les conducteurs : plus personne n'est au volant.
        assert!(wheels[i].vehicle().is_none());
        let own = u32::try_from(status["id"].as_u64().unwrap()).unwrap();
        for screen in 0..2 {
            let entity = players[screen].mirror_entity(own).unwrap();
            let t = mirrors[screen].get::<Transform3d>(entity).unwrap();
            let gap = (t.translation - truth).length();
            let turn = se_vehicle::physics::wrap_angle(
                (t.rotation.y - status["heading_deg"].as_f64().unwrap() as f32).to_radians(),
            );
            println!("écran {screen}, voiture {i} : écart {gap:.4} m, {turn:.4} rad");
            assert!(
                gap < 0.05 && turn.abs() < 0.03,
                "écran {screen}, voiture {i}"
            );
        }
        let front = status["car"]["damage_percent"]["front"].as_f64().unwrap();
        assert!(front > 30.0, "{status}");
        assert!(status["speed_ms"].as_f64().unwrap() < 0.2, "{status}");
    }
    // Choc entre voitures égales : dégâts semblables.
    let damage = |i: usize| told[i]["car"]["damage_percent"]["front"].as_f64().unwrap();
    assert!((damage(0) - damage(1)).abs() < 15.0);
}

/// Phase 207 : le conducteur prédit la chaleur et l'usure de ses pneus mesurés comme le serveur.
#[test]
fn a_driver_online_feels_the_same_measured_tyres() {
    let (mut game, mcp, token, scratch) = game();
    let mut options = ClientOptions::new(game.net.local_addr().unwrap(), "Alice");
    options.lag = LagSettings {
        latency: Duration::from_millis(50),
        jitter: Duration::from_millis(5),
        loss: 0.0,
    };
    let mut player = NetClient::connect(options).unwrap();
    let mut wheels = VehicleClient::new();
    let ground = SimpleGround::flat();
    let (tx, rx) = mpsc::channel::<()>();
    let ai = thread::spawn(move || {
        let mut ai = Ai::new(mcp, token);
        let start = Instant::now();
        let passenger = loop {
            let list = ai.call("list_players", json!({}));
            if list["total"] == 1 {
                break list["players"][0]["entity_id"].clone();
            }
            assert!(start.elapsed() < Duration::from_secs(20), "joueur absent");
            thread::sleep(Duration::from_millis(100));
        };
        let car = ai.call("vehicle_spawn", json!({ "preset": "berline" }))["id"].clone();
        ai.call("vehicle_tyre", json!({ "id": car, "measured": true }));
        ai.call(
            "vehicle_enter",
            json!({ "id": car, "passenger": passenger }),
        );
        tx.send(()).unwrap();
    });
    let (mut last, mut ready) = (Instant::now(), None);
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        game.poll();
        let now = Instant::now();
        let dt = now - last;
        last = now;
        if rx.try_recv().is_ok() {
            ready = Some(now);
        }
        let since = ready.map_or(0.0, |r: Instant| (now - r).as_secs_f32());
        // Une seconde pour monter, puis des virages à pleins gaz.
        let input = match since {
            s if s < 1.0 => MoveInput::default(),
            s if s < 4.0 => drive_input(1, 0, 0),
            s if s < 5.5 => drive_input(1, 1, 0),
            _ => drive_input(1, -1, 0),
        };
        player.update(dt, input);
        wheels.update(&player, &ground, dt.as_secs_f32());
        if since > 7.0 {
            break;
        }
        assert!(now < deadline, "test trop long");
        thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    }
    ai.join().unwrap();
    let _ = std::fs::remove_dir_all(&scratch);
    let car = wheels.predicted_state().unwrap();
    let rubber = car.car.rubber;
    println!("{:?} {} m/s {rubber:?}", wheels.stats(), car.ground_speed());
    assert!(car.ground_speed() > 12.0, "la voiture a roulé");
    assert!(rubber.core[0] > rubber.ambient + 0.2 && rubber.lost_mm(0)[1] > 0.0);
    // La même gomme des deux côtés : quelques millimètres, comme avec les pneus d'origine.
    assert!(wheels.stats().max_correction < 0.02, "{:?}", wheels.stats());
}

#[test]
fn a_hundred_realistic_cars_fit_in_a_tick() {
    let (game, _, _, scratch) = game();
    let mut world = game.engine.world;
    let names = ["berline", "sportive", "rallye", "camion"];
    for i in 0..100u64 {
        let params = se_vehicle::VehicleType::preset(names[(i % 4) as usize])
            .unwrap()
            .component();
        let at = glam::Vec2::new((i % 10) as f32 * 9.0 - 45.0, (i / 10) as f32 * 12.0 - 60.0);
        let state = se_vehicle::initial_state(
            &params.params,
            &SimpleGround::flat(),
            at,
            None,
            i as f32 * 0.7,
        );
        let half = glam::Vec2::splat(70.0);
        world.spawn((
            EntityId(1_000_000 + i),
            params,
            state,
            state.transform(&Transform3d::IDENTITY),
            se_vehicle::VehicleAi::new(i + 1, -half, half),
        ));
    }
    let mut hits = 0;
    let mut times = Vec::new();
    for _ in 0..300 {
        let start = Instant::now();
        vehicle_step_system(&mut world);
        times.push(start.elapsed().as_secs_f32() * 1000.0);
        hits += world.resource::<se_vehicle::VehicleHits>().0.len();
    }
    let moving = world
        .query::<(&Vehicle, &VehicleState)>()
        .iter(&world)
        .filter(|(_, s)| s.ground_speed() > 1.0)
        .count();
    let _ = std::fs::remove_dir_all(&scratch);
    times.sort_unstable_by(f32::total_cmp);
    let (median, worst) = (times[150], times[298]);
    println!("100 voitures : {median:.2} ms par tick, 99,7 % sous {worst:.2} ms, {hits} chocs");
    assert!(moving > 50, "{moving} voitures roulent");
    assert!(hits > 20, "{hits} chocs");
    // Compilation de débogage, sur une machine partagée : la médiane fait foi.
    assert!(median < 50.0, "{median} ms");
    if !cfg!(debug_assertions) {
        assert!(worst < 50.0, "{worst} ms");
    }
}
