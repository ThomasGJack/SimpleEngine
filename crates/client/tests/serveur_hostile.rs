//! Chasse aux bugs (phase 107) : un serveur modifié envoie n'importe quoi au vrai client
//! (messages JSON aux valeurs absurdes, instantanés abîmés, octets au hasard). Le client ne
//! plante pas, ne se fige pas, et se reconnecte ensuite à un serveur normal.
//!
//! Tirages fixes : un échec se rejoue à l'identique. `SE_HOSTILE_GRAINE=N` en essaie d'autres,
//! `SE_HOSTILE_VERBEUX=1` écrit chaque message.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use client::net_game::{NetOptions, NetSession};
use se_core::Engine;
use se_ecs::{Name, Transform, Transform3d};
use se_net::{ClientState, MoveInput, NetServer, Replicated, ReplicationRegistry, ServerConfig};
use serde_json::{Value, json};

/// Générateur minuscule (xorshift), suffisant pour des tirages reproductibles.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn pick<T: Clone>(&mut self, items: &[T]) -> T {
        items[(self.next() % items.len() as u64) as usize].clone()
    }

    fn bytes(&mut self, max: u64) -> Vec<u8> {
        (0..self.next() % max).map(|_| self.next() as u8).collect()
    }
}

/// Remplace au hasard des nombres et des textes de `value`.
fn corrupt(value: &mut Value, rng: &mut Rng) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(|v| corrupt(v, rng)),
        Value::Object(map) => map.values_mut().for_each(|v| corrupt(v, rng)),
        _ if rng.next().is_multiple_of(4) => {
            *value = rng.pick(&[
                json!(0),
                json!(-1),
                json!(1e30),
                json!(-3e38),
                json!(1e300),
                json!(u16::MAX),
                json!(u32::MAX),
                json!(u64::MAX),
                json!(i64::MIN),
                json!(null),
                json!(""),
                json!("../../hors_du_cache"),
                json!("client\\..\\..\\..\\x.luau"),
                json!("é\u{0}\n\u{202e}"),
                json!("x".repeat(3000)),
                json!([]),
                json!({}),
            ]);
        }
        _ => {}
    }
}

fn components(rng: &mut Rng) -> Value {
    let parent = rng.pick(&[1, 2, 3, 4, 5]);
    rng.pick(&[
        json!({ "Name": "a", "Transform": { "translation": [1.0, 2.0], "rotation": 0.0, "scale": [1.0, 1.0] } }),
        json!({ "Transform3d": { "translation": [1.0, 2.0, 3.0], "rotation": [0.0, 90.0, 0.0], "scale": [1.0, 1.0, 1.0] },
                "Model3d": { "model": "models/personnage.glb" } }),
        json!({ "Transform3d": { "translation": [1.0, 0.0, 0.0] }, "Animator": { "clip": "marche", "speed": 1.0, "time": 0.5 } }),
        json!({ "Transform3d": { "translation": [1.0, 0.0, 0.0] },
                "Parent": { "id": parent, "local": { "translation": [1.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0] } } }),
        json!({ "Transform3d": {}, "Vehicle": { "kind": "car", "max_speed": 20.0 }, "VehicleState": {} }),
        json!({ "Transform3d": {}, "Rubble": { "shape": { "box": { "half_extents": [1.0, 1.0, 0.1] } },
                "pieces": 12, "origin": [0.1, 0.1, 0.0], "seed": 3, "strength": 1.0, "density": 2000.0,
                "friction": 0.6, "broken_at": 1, "tint": [1.0, 1.0, 1.0, 1.0], "movable": false } }),
        json!({ "Transform3d": {}, "SoftBody": { "shape": { "sphere": { "radius": 0.3 } }, "cells": 4 } }),
        json!({ "Transform3d": {}, "WindSource": { "kind": "fan", "radius": 1.0, "speed": 5.0 },
                "LiquidTank": { "size": [1.0, 1.0, 1.0] } }),
        json!({ "Parent": null }),
        json!({ "Transform": null }),
    ])
}

fn reliable(rng: &mut Rng, player: u32) -> Vec<u8> {
    let net_id = rng.pick(&[player, 1, 2, 3, 4, 5, 6, 7, 8, u32::MAX]);
    let parts = components(rng);
    let mut message = rng.pick(&[
        json!({ "welcome": { "protocol_version": se_net::PROTOCOL_VERSION, "client_id": 1, "player": player,
            "session_token": "a", "tick_rate": 20.0, "player_speed": 5.0, "resumed": false,
            "walk_clip": "marche", "idle_clip": "repos" } }),
        json!({ "spawn": { "net_id": net_id, "components": parts } }),
        json!({ "spawn": { "net_id": net_id, "components": parts } }),
        json!({ "update": { "net_id": net_id, "components": parts } }),
        json!({ "patch": { "net_id": net_id, "components": parts } }),
        json!({ "despawn": { "net_id": net_id } }),
        json!({ "resource": { "bundle": { "resource": "demo", "stopped": false,
            "manifest": "version = 1\nname = \"demo\"\nclient_scripts = [\"client/a.luau\"]\n",
            "files": [{ "path": "client/a.luau", "source": "function on_tick(dt) end" }] } } }),
        json!({ "update_announce": { "seconds_left": 30.0, "message": "mise à jour" } }),
        json!({ "environment": { "environment": { "time_of_day": 12.0, "day_length": 600.0 } } }),
        json!({ "extension": { "kind": "living_city", "payload": { "seed": 1, "size": [1e9, 1e9],
            "trees": 4_000_000_000u32 } } }),
        json!({ "extension": { "kind": "xr_hands", "payload": [1, 2] } }),
        json!({ "extension": { "kind": "inventory", "payload": {
            "capacity": 4_000_000_000u32, "slots": [[1, "pain", 2], [4_000_000_000u32, "or", 1]] } } }),
        json!({ "extension": { "kind": "action_result", "payload": {
            "seq": 1, "accepted": false, "tick": 5, "reason": "non" } } }),
        json!({ "extension": { "kind": "script", "payload": { "name": "a", "event": "a", "data": {} } } }),
        json!({ "extension": { "kind": "world_sound", "payload": { "t": 5,
            "b": [{ "material": "steel", "outline": { "Ball": 0.1 }, "mass": 2.0 },
                  { "material": "oak", "outline": { "Box": [1.0, 0.1, 1.0] } }],
            "s": [[false, [0, 100, 0], [0, 1], 300, 100, 70, 4]],
            "r": [[7, [0, 0, 0], [0, 1], false, 100, 20, 100, 50]] } } }),
        json!({ "extension": { "kind": "race_state", "payload": {
            "phase": "racing", "clock": 1.0, "slot": 0, "hud": {} } } }),
        json!({ "extension": { "kind": "race_course", "payload": { "game": {}, "camera": {},
            "nodes": [{ "p": [0.0, 0.0, 0.0], "w": 12.0 }, { "p": [9e8, 0.0, 0.0], "w": 12.0 },
                      { "p": [0.0, 0.0, 9e8], "w": 12.0 }] } } }),
        json!({ "combat": { "shooter": 1, "seq": 1, "target": player, "hit": true, "damage": 5.0,
            "health_left": 10.0 } }),
        json!({ "notice": { "kind": "announce", "message": "bonjour" } }),
        json!({ "chat": { "from": "Ana", "text": "salut" } }),
        json!({ "queued": { "position": 1, "total": 3, "slots": 2 } }),
        json!({ "chat_message": { "message": { "from": 1, "from_name": "Ana", "text": "salut",
            "channel": "global", "position": [1.0, 2.0] } } }),
    ]);
    if !rng.next().is_multiple_of(4) {
        corrupt(&mut message, rng);
    }
    let mut bytes = message.to_string().into_bytes();
    if rng.next().is_multiple_of(10) {
        let cut = rng.next() as usize % bytes.len();
        bytes.truncate(cut);
        bytes.extend(rng.bytes(20));
    }
    bytes
}

/// Trame de module (type 9), sorte 119 (destruction), aux nombres absurdes, à la bonne longueur ou presque.
fn destruction(rng: &mut Rng) -> Vec<u8> {
    let shards = rng.next().is_multiple_of(2);
    let mut bytes = vec![9, 119, if shards { 1 } else { 2 }];
    let net_id: u32 = rng.pick(&[1, 2, 3, 4, 5, 6, 7, 8]);
    bytes.extend(net_id.to_le_bytes());
    bytes.extend((rng.next() as u32 % 100).to_le_bytes());
    if shards {
        bytes.extend((rng.next() as u16 % 4).to_le_bytes());
    }
    for _ in 0..if shards { 4 } else { 5 } {
        let v: f32 = rng.pick(&[0.0, 9.81, -9.81, 1e30, -3e38, 1e-38, 2.0]);
        bytes.extend(v.to_le_bytes());
    }
    let more = if shards {
        12
    } else {
        6 + 4 * (rng.next() % 90)
    };
    bytes.extend((0..more).map(|_| rng.next() as u8));
    bytes
}

/// Paquets non fiables : vrais instantanés du serveur abîmés, ou octets au hasard derrière
/// chaque type connu.
fn unreliable(rng: &mut Rng) -> Vec<u8> {
    if rng.next().is_multiple_of(3) {
        return destruction(rng);
    }
    let mut bytes = vec![(rng.next() % 12) as u8, (2 + rng.next() % 2) as u8];
    bytes.extend(rng.bytes(300));
    bytes
}

struct Play {
    engine: Engine,
    server: NetServer,
    last: Instant,
    cache: PathBuf,
}

impl Play {
    fn new(name: &str, three_d: bool) -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        for i in 0..6 {
            let entity = engine
                .world
                .spawn((Name::new(format!("e{i}")), Replicated))
                .id();
            if three_d {
                engine
                    .world
                    .entity_mut(entity)
                    .insert(Transform3d::default());
            } else {
                engine
                    .world
                    .entity_mut(entity)
                    .insert(Transform::from_xy(i as f32, 0.0));
            }
        }
        let config = ServerConfig {
            bind: [127, 0, 0, 1].into(),
            port: 0,
            slots: 8,
            player_model: three_d.then(|| "models/personnage.glb".to_owned()),
            ..ServerConfig::default()
        };
        let cache = std::env::temp_dir().join(format!("se_hostile_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&cache);
        Self {
            engine,
            server: NetServer::bind(&config, ReplicationRegistry::base()).unwrap(),
            last: Instant::now(),
            cache,
        }
    }

    fn session(&self) -> NetSession {
        let args = [
            "--connect".to_owned(),
            self.server.local_addr().unwrap().to_string(),
            "--headless".to_owned(),
            "--resource-cache".to_owned(),
            self.cache.join("scripts").display().to_string(),
        ];
        NetSession::new(NetOptions::parse(args).unwrap()).unwrap()
    }

    fn frame(&mut self, client: &mut NetSession) {
        std::thread::sleep(Duration::from_millis(1));
        let now = Instant::now();
        let dt = now - self.last;
        self.last = now;
        self.server.receive(dt, &mut self.engine.world);
        self.server.apply_inputs(&mut self.engine.world, 0.05);
        self.engine.tick();
        self.server
            .send(&mut self.engine.world, &self.engine.registry);
        self.server.drain_events();
        let start = Instant::now();
        client.frame(
            dt,
            MoveInput {
                x: 1,
                ..MoveInput::default()
            },
        );
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "image du client figée {:?}",
            start.elapsed()
        );
    }

    fn join(&mut self) -> (NetSession, u64) {
        let mut client = self.session();
        let end = Instant::now() + Duration::from_secs(10);
        while client.net.state() != &ClientState::Connected && Instant::now() < end {
            self.frame(&mut client);
        }
        assert_eq!(client.net.state(), &ClientState::Connected);
        let id = client.net.client_id().unwrap();
        (client, id)
    }
}

fn play(name: &str, three_d: bool, seed: u64) {
    let verbose = std::env::var_os("SE_HOSTILE_VERBEUX").is_some();
    let shift = std::env::var("SE_HOSTILE_GRAINE").map_or(0, |s| s.parse::<u64>().unwrap());
    let mut rng = Rng(seed ^ (shift << 24));
    let mut play = Play::new(name, three_d);
    let (mut client, mut id) = play.join();
    for _ in 0..1500 {
        // Un message absurde peut légitimement couper la partie : le joueur revient.
        if client.net.state() != &ClientState::Connected {
            (client, id) = play.join();
        }
        let player = client.net.player().unwrap_or(1);
        for _ in 0..3 {
            let bytes = reliable(&mut rng, player);
            if verbose {
                println!("> {}", String::from_utf8_lossy(&bytes));
            }
            play.server.send_raw(id, true, bytes);
            play.server.send_raw(id, false, unreliable(&mut rng));
        }
        play.frame(&mut client);
    }
    // Rien n'est sorti du cache de scripts.
    let outside: Vec<_> = std::fs::read_dir(&play.cache)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.file_name()))
        .filter(|n| n != "scripts")
        .collect();
    assert!(outside.is_empty(), "écrit hors du cache : {outside:?}");
    drop(client);
    play.join();
    let _ = std::fs::remove_dir_all(&play.cache);
}

#[test]
fn hostile_server_in_2d() {
    play("2d", false, 0x5E_1001);
}

#[test]
fn hostile_server_in_3d() {
    play("3d", true, 0x5E_1002);
}

/// Fréquences qui arrêtaient ou figeaient le client.
#[test]
fn an_invalid_tick_rate_is_refused_with_a_message() {
    let mut play = Play::new("hz", false);
    for rate in [0.0, -20.0, 1e-300, 1e300, 0.5, 1001.0] {
        let (mut client, id) = play.join();
        let welcome = json!({ "welcome": { "protocol_version": se_net::PROTOCOL_VERSION, "client_id": 1, "player": 1,
            "session_token": "a", "tick_rate": rate, "player_speed": 5.0, "resumed": false } });
        play.server
            .send_raw(id, true, welcome.to_string().into_bytes());
        for _ in 0..200 {
            play.frame(&mut client);
            if client.net.state() != &ClientState::Connected {
                break;
            }
        }
        match client.net.state() {
            ClientState::Rejected(m) => assert!(m.contains("Hz") && m.contains("1 à 1000"), "{m}"),
            other => panic!("{rate} Hz accepté : {other:?}"),
        }
    }
    let _ = std::fs::remove_dir_all(&play.cache);
}
