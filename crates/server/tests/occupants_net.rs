//! Conducteur et passager vus par deux vrais joueurs en ligne, scène montée par le MCP :
//! - Alice conduit, Bob est à côté : sur les deux écrans, chacun est assis au même endroit de
//!   la voiture affichée, tête sous le toit, mains d'Alice sur le volant, pendant qu'elle roule ;
//! - la voiture percute un mur : les deux sont éjectés, et les deux écrans montrent la même
//!   chute, au même endroit que le serveur ;
//! - une fois relevé, chacun peut remarcher.

#![allow(clippy::unwrap_used)]

mod common;

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use se_anim::{
    ActiveRagdoll, AnimAssets, RagdollState, advance_local, register_anim_components,
    sitting_report,
};
use se_command::{CommandHistory, EntityId};
use se_ecs::{ComponentRegistry, MoveLock, Transform3d};
use se_mcp::{McpConfig, McpLog, McpServer, RunState};
use se_net::{ClientOptions, LagSettings, MoveInput, NetClient, ServerConfig};
use se_vehicle::controls::drive_input;
use se_vehicle::{Seated, SimpleGround, VehicleClient, register_vehicle_components};
use serde_json::{Value, json};
use server::{GameServer, ServerMcp, server_tool_defs};

use common::Ai;

const NAMES: [&str; 2] = ["Alice", "Bob"];

fn net_id(id: &Value) -> u32 {
    u32::try_from(id.as_u64().unwrap()).unwrap()
}

/// Un occupant dans le repère de la voiture affichée.
fn in_car(world: &World, body: Entity, car: Entity) -> glam::Vec3 {
    let (b, c) = (
        world.get::<Transform3d>(body).unwrap(),
        world.get::<Transform3d>(car).unwrap(),
    );
    c.matrix().inverse().transform_point3(b.translation)
}

#[test]
fn two_players_see_the_same_driver_and_the_same_crash() {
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
    // Les modèles calculés par le MCP vont dans un dossier à part.
    let scratch = std::env::temp_dir().join(format!("se_occupants_{}", std::process::id()));
    std::fs::create_dir_all(scratch.join("models")).unwrap();
    std::fs::copy(
        assets.join("models/personnage.glb"),
        scratch.join("models/personnage.glb"),
    )
    .unwrap();
    game.mcp = Some(ServerMcp {
        server,
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets_root: scratch.clone(),
    });
    let udp = game.net.local_addr().unwrap();
    let mut players: Vec<NetClient> = NAMES
        .iter()
        .map(|name| {
            let mut options = ClientOptions::new(udp, *name);
            options.lag = LagSettings {
                latency: Duration::from_millis(40),
                jitter: Duration::from_millis(5),
                loss: 0.0,
            };
            NetClient::connect(options).unwrap()
        })
        .collect();
    let mut registry = ComponentRegistry::with_base_components();
    register_vehicle_components(&mut registry).unwrap();
    register_anim_components(&mut registry).unwrap();
    let mut mirrors: Vec<World> = (0..2)
        .map(|_| {
            let mut w = World::new();
            w.insert_resource(AnimAssets::new(&assets));
            w
        })
        .collect();
    let mut wheels = [VehicleClient::new(), VehicleClient::new()];
    let ground = SimpleGround::flat();

    let (tx, rx) = mpsc::channel::<Value>();
    let ai = thread::spawn(move || {
        let mut ai = Ai::new(addr, token);
        let start = Instant::now();
        let list = loop {
            let list = ai.call("list_players", json!({}));
            if list["total"] == 2 {
                break list;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "joueurs absents");
            thread::sleep(Duration::from_millis(100));
        };
        let id = |name: &str| {
            list["players"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["name"] == name)
                .unwrap()["entity_id"]
                .clone()
        };
        ai.call(
            "create_entity",
            json!({"components": {"Name": "mur",
                "Transform3d": {"translation": [0, 1, -45]},
                "Collider3d": {"shape": {"box": {"half_extents": [6, 1, 0.5]}}}}}),
        );
        let car = ai.call(
            "vehicle_spawn",
            json!({"preset": "sportive", "position": [0.0, 0.0, 45.0]}),
        )["id"]
            .clone();
        for (seat, name) in NAMES.iter().enumerate() {
            ai.call(
                "set_component",
                json!({"id": id(name), "component": "Model3d",
                       "value": {"model": "models/personnage.glb"}}),
            );
            ai.call(
                "vehicle_enter",
                json!({"id": car, "passenger": id(name), "seat": seat}),
            );
        }
        tx.send(json!({"car": car, "Alice": id("Alice"), "Bob": id("Bob")}))
            .unwrap();
    });

    let mut told: Option<(Instant, Value)> = None;
    let mut last = Instant::now();
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut checked = 0;
    let mut worst = 0.0f32;
    let mut top = 0.0f32;
    let mut states: [[Vec<RagdollState>; 2]; 2] = Default::default();
    let mut locked = false;
    let mut standing: Option<Instant> = None;
    loop {
        game.poll();
        let now = Instant::now();
        let dt = now - last;
        last = now;
        if let Ok(v) = rx.try_recv() {
            told = Some((now, v));
        }
        let since = told.as_ref().map_or(0.0, |t| (now - t.0).as_secs_f32());
        for i in 0..2 {
            let input = if i == 0 && (5.5..12.0).contains(&since) {
                drive_input(1, 0, 0)
            } else {
                MoveInput::default()
            };
            players[i].update(dt, input);
            wheels[i].update(&players[i], &ground, dt.as_secs_f32());
            players[i].sync_world(&mut mirrors[i], &registry);
            wheels[i].sync_world(&players[i], &mut mirrors[i], dt.as_secs_f32());
            let tick = players[i].display_tick();
            advance_local(&mut mirrors[i], dt.as_secs_f32(), tick);
        }
        if let Some(s) = wheels[0].predicted_state() {
            top = top.max(s.ground_speed());
        }
        if let Some((_, ids)) = &told {
            let find = |world: &mut World, name: &str| {
                se_ecs::find_entity(world, EntityId(ids[name].as_u64().unwrap()))
            };
            let truth: Vec<Entity> = NAMES
                .iter()
                .filter_map(|n| find(&mut game.engine.world, n))
                .collect();
            let aboard = truth
                .iter()
                .all(|e| game.engine.world.get::<Seated>(*e).is_some());
            locked |= truth
                .iter()
                .any(|e| game.engine.world.get::<MoveLock>(*e).is_some());
            let mut places: Vec<[glam::Vec3; 2]> = Vec::new();
            for (screen, mirror) in mirrors.iter_mut().enumerate() {
                let net = |id: &str| net_id(&ids[id]);
                let Some(car) = players[screen].mirror_entity(net("car")) else {
                    continue;
                };
                let bodies = NAMES.map(|n| players[screen].mirror_entity(net(n)));
                let [Some(alice), Some(bob)] = bodies else {
                    continue;
                };
                for (who, body) in [alice, bob].into_iter().enumerate() {
                    if let Some(rag) = mirror.get::<ActiveRagdoll>(body)
                        && states[screen][who].last() != Some(&rag.state)
                    {
                        states[screen][who].push(rag.state);
                    }
                }
                // Assis, de l'arrêt jusque peu avant le mur.
                if aboard && since > 5.0 {
                    let driver = sitting_report(mirror, alice).unwrap();
                    let rider = sitting_report(mirror, bob).unwrap();
                    assert!(
                        driver.progress > 0.99 && rider.progress > 0.99,
                        "écran {screen} : {driver:?} {rider:?}"
                    );
                    for r in [&driver, &rider] {
                        assert!(r.head_clearance.unwrap() > 0.02, "écran {screen} : {r:?}");
                    }
                    let hands = driver.hands_to_wheel.unwrap();
                    assert!(
                        hands.iter().all(|h| *h < 0.05),
                        "écran {screen} : {hands:?}"
                    );
                    places.push([in_car(mirror, alice, car), in_car(mirror, bob, car)]);
                }
            }
            if let [a, b] = places.as_slice() {
                checked += 1;
                worst = worst.max(a[0].distance(b[0])).max(a[1].distance(b[1]));
            }
            if since > 12.0 {
                let up = truth.iter().all(|e| {
                    game.engine
                        .world
                        .get::<ActiveRagdoll>(*e)
                        .is_some_and(|r| r.falls == 1 && r.state == RagdollState::Standing)
                        && game.engine.world.get::<MoveLock>(*e).is_none()
                });
                // Les écrans montrent le serveur avec un peu de retard.
                let up_since = *standing.get_or_insert(now);
                if !up {
                    standing = None;
                } else if since > 15.0 && now - up_since > Duration::from_millis(700) {
                    let mut apart = 0.0f32;
                    for (screen, mirror) in mirrors.iter().enumerate() {
                        for (name, e) in NAMES.iter().zip(&truth) {
                            let id = net_id(&ids[*name]);
                            let seen = players[screen].mirror_entity(id).unwrap();
                            let at = mirror.get::<Transform3d>(seen).unwrap().translation;
                            let real = game.engine.world.get::<Transform3d>(*e).unwrap();
                            println!(
                                "écran {screen}, {name} : {at} (serveur {})",
                                real.translation
                            );
                            apart = apart.max(at.distance(real.translation));
                        }
                    }
                    assert!(apart < 0.1, "écart après la chute : {apart} m");
                    break;
                }
            }
        }
        assert!(
            now < deadline,
            "test trop long : {top} m/s, {states:?}, {checked} images"
        );
        thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    }
    ai.join().unwrap();
    let _ = std::fs::remove_dir_all(&scratch);
    println!(
        "choc à {:.0} km/h, {checked} images, écart {worst} m, {states:?}",
        top * 3.6
    );
    assert!(checked > 50, "{checked}");
    assert!(worst < 0.01, "même place sur les deux écrans : {worst} m");
    assert!(locked, "un corps en pleine chute ne marche pas");
    for screen in &states {
        for who in screen {
            assert!(who.contains(&RagdollState::Falling), "{states:?}");
            assert_eq!(who.last(), Some(&RagdollState::Standing), "{states:?}");
        }
    }
}
