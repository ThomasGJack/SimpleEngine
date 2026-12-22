//! Validation de la phase 30 : **100 véhicules en réseau fluides à 150 ms de latence**.
//!
//! Vrai serveur (`GameServer`, village 3D) + deux vrais clients UDP dont chaque paquet est
//! retardé de 75 ms dans chaque sens (**RTT = 150 ms**, gigue ± 5 ms). Une IA, par le MCP en
//! HTTP, crée 98 véhicules conduits par des bots (voitures, motos, bateaux sur un lac,
//! avions en vol, chevaux) plus une voiture et un cheval près des joueurs. Alice monte dans
//! la voiture, Bob sur le cheval (bouton `use`), puis ils conduisent ≥ 30 s.
//!
//! Mesuré et vérifié :
//! - réponse immédiate : la prédiction du véhicule local bouge dès le premier tick
//!   d'entrée, sans attendre l'aller-retour ;
//! - corrections : écart entre la prédiction et l'état serveur (physique déterministe) ;
//! - fluidité des véhicules distants, image par image (≈ 60 i/s) : aucune image figée au
//!   milieu d'un mouvement, aucun saut ;
//! - tick serveur et Ko/s par client (`server_metrics`, `list_players`).
//!
//! `cargo test --release -p server --test vehicles -- --nocapture`

#![allow(clippy::unwrap_used)]

mod common;

use std::collections::HashMap;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use glam::{Vec2, Vec3};
use se_command::CommandHistory;
use se_ecs::{ComponentRegistry, Transform3d};
use se_mcp::{McpConfig, McpLog, McpServer, RunState};
use se_net::{ClientOptions, ClientState, LagSettings, MoveInput, NetClient, ServerConfig};
use se_vehicle::controls::{BUTTON_SPRINT, BUTTON_USE, drive_input};
use se_vehicle::{
    GroundResource, Lake, SimpleGround, Vehicle, VehicleClient, VehicleKind,
    register_vehicle_components,
};
use serde_json::{Value, json};
use server::{GameServer, ServerMcp, server_tool_defs};

use common::Ai;

/// Durée de conduite simulée.
const DRIVE_SECS: u64 = 32;
/// Retard par sens.
const ONE_WAY: Duration = Duration::from_millis(75);
/// Retard d'affichage des véhicules distants (3 ticks : absorbe la gigue et un paquet
/// en retard sans jamais manquer d'échantillon).
const INTERPOLATION_DELAY: Duration = Duration::from_millis(150);
/// Temps laissé aux clients, avec 8 Ko/s chacun, pour recevoir toute la flotte.
const ARRIVAL: Duration = Duration::from_secs(8);
/// Intervalle entre deux images affichées.
const FRAME: Duration = Duration::from_millis(16);

fn world_ground() -> SimpleGround {
    SimpleGround::flat().with_lake(Lake {
        min: Vec2::new(-150.0, -45.0),
        max: Vec2::new(-60.0, 45.0),
        level: 0.0,
        depth: 3.0,
    })
}

/// Choc de moins d'une seconde : l'affichage le montre après le serveur.
fn just_struck(struck: &HashMap<u32, Instant>, id: u32) -> bool {
    struck
        .get(&id)
        .is_some_and(|at| at.elapsed() < Duration::from_secs(1))
}

/// Fluidité des véhicules distants vus par un client.
#[derive(Debug, Default)]
struct Smoothness {
    /// (déplacement de l'image précédente, de l'image courante) par véhicule.
    last: HashMap<u32, (Vec3, f32, f32, u32)>,
    frames: u64,
    frozen: u64,
    jumps: u64,
    max_step: f32,
}

impl Smoothness {
    /// Relève la pose affichée de chaque véhicule distant. Une image est « figée » si le
    /// véhicule ne bouge pas alors qu'il bougeait à l'image d'avant et à celle d'après ; un
    /// « saut » est un déplacement 4 fois plus grand que ses voisins (et > 0,3 m).
    /// Un véhicule qui vient d'être percuté peut s'arrêter net : il est relevé de nouveau
    /// une fois le choc passé.
    fn observe(
        &mut self,
        client: &NetClient,
        mirror: &bevy_ecs::world::World,
        own: Option<u32>,
        struck: &HashMap<u32, Instant>,
    ) {
        let mut seen = Vec::new();
        for (net_id, remote) in client.entities() {
            if Some(*net_id) == own
                || !remote.components.contains_key("Vehicle")
                || just_struck(struck, *net_id)
            {
                continue;
            }
            let Some(t) = client
                .mirror_entity(*net_id)
                .and_then(|e| mirror.get::<Transform3d>(e))
            else {
                continue;
            };
            seen.push(*net_id);
            let p = t.translation;
            match self.last.get_mut(net_id) {
                None => {
                    self.last.insert(*net_id, (p, -1.0, -1.0, 0));
                }
                Some((last_p, d_prev, d_cur, age)) => {
                    let d_next = p.distance(*last_p);
                    // Fenêtre de 3 images, après 30 images de présence (entrée dans l'AOI).
                    if *age > 30 && *d_prev >= 0.0 {
                        self.frames += 1;
                        // Reparti bien plus lentement, le véhicule a heurté quelque chose : un
                        // arrêt vrai.
                        let resumed = d_next > 0.01_f32.max(0.25 * *d_prev);
                        if *d_cur < 1e-4 && *d_prev > 0.01 && resumed {
                            self.frozen += 1;
                            let kind = remote.components["Vehicle"]["params"]
                                .as_object()
                                .and_then(|o| o.keys().next().cloned());
                            println!(
                                "image figée du véhicule {net_id} ({kind:?}) : {d_prev} → {d_cur} → {d_next} m"
                            );
                        }
                        if *d_cur > 0.3 && *d_cur > 4.0 * d_prev.max(d_next) {
                            self.jumps += 1;
                            println!("saut du véhicule {net_id} : {d_prev} → {d_cur} → {d_next} m");
                        }
                        self.max_step = self.max_step.max(*d_cur);
                    }
                    *d_prev = *d_cur;
                    *d_cur = d_next;
                    *last_p = p;
                    *age += 1;
                }
            }
        }
        self.last.retain(|id, _| seen.contains(id));
    }
}

#[test]
fn hundred_vehicles_smooth_at_150_ms() {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("server3d.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    let mut game = GameServer::new(&config).unwrap();
    game.engine
        .world
        .insert_resource(GroundResource::new(world_ground()));
    let mut mcp_config = McpConfig::with_client("claude-code");
    mcp_config.port = 0;
    let token = mcp_config.clients[0].token.clone();
    let server = McpServer::start_http_with_tools(mcp_config, server_tool_defs()).unwrap();
    let mcp_addr = server.addr().unwrap();
    // Modèles générés dans un dossier temporaire (pas dans les assets du dépôt).
    let scratch = std::env::temp_dir().join(format!("se_vehicles_{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    game.mcp = Some(ServerMcp {
        server,
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets_root: scratch.clone(),
    });
    let udp = game.net.local_addr().unwrap();
    let lag = LagSettings {
        latency: ONE_WAY,
        jitter: Duration::from_millis(5),
        loss: 0.0,
    };
    let mut players: Vec<NetClient> = ["Alice", "Bob"]
        .iter()
        .map(|name| {
            let mut options = ClientOptions::new(udp, *name);
            options.lag = lag;
            options.interpolation_delay = INTERPOLATION_DELAY;
            NetClient::connect(options).unwrap()
        })
        .collect();
    let mut registry = ComponentRegistry::with_base_components();
    register_vehicle_components(&mut registry).unwrap();
    let mut mirrors: Vec<bevy_ecs::world::World> =
        (0..2).map(|_| bevy_ecs::world::World::new()).collect();
    let mut vehicles = [VehicleClient::new(), VehicleClient::new()];
    let ground = world_ground();

    let (tx, rx) = mpsc::channel::<(&'static str, Value)>();
    let ai = thread::spawn(move || {
        let mut ai = Ai::new(mcp_addr, token);
        let start = Instant::now();
        let players = loop {
            let list = ai.call("list_players", json!({}));
            if list["total"] == 2 {
                break list;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "joueurs absents");
            thread::sleep(Duration::from_millis(100));
        };
        // Position 3D d'un joueur (plan au sol : x, −z).
        let at = |name: &str| {
            let p = players["players"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["name"] == name)
                .unwrap()["position"]
                .clone();
            (p[0].as_f64().unwrap(), -p[1].as_f64().unwrap())
        };
        let (ax, az) = at("Alice");
        let (bx, bz) = at("Bob");
        println!("Alice ({ax:.1}, {az:.1}), Bob ({bx:.1}, {bz:.1})");
        let car = ai.call(
            "vehicle_spawn",
            json!({"kind": "car", "position": [ax, 0.0, az + 2.5], "name": "voiture d'Alice"}),
        );
        let horse = ai.call(
            "vehicle_spawn",
            json!({"kind": "horse", "position": [bx, 0.0, bz - 12.0], "name": "cheval de Bob"}),
        );
        // Les joueurs montent avant l'arrivée de la flotte : elle pousse les piétons, qui
        // manqueraient leur véhicule.
        tx.send(("ready", json!({"car": car["id"], "horse": horse["id"]})))
            .unwrap();
        thread::sleep(Duration::from_millis(4500));
        // 98 véhicules conduits par des bots. Depuis la phase 118, les véhicules se percutent :
        // ceux qui roulent forment une couronne autour des joueurs, pour mesurer ici la
        // fluidité du réseau seule. Les chocs : `voitures_realistes.rs`.
        let mut spawned = 2;
        let fleet: [(&str, usize, [f64; 2], [f64; 2]); 5] = [
            ("car", 36, [0.0, 0.0], [12.0, 12.0]),
            ("moto", 16, [0.0, 0.0], [12.0, 12.0]),
            ("boat", 14, [-105.0, 0.0], [35.0, 35.0]),
            ("plane", 12, [40.0, 0.0], [80.0, 80.0]),
            ("horse", 20, [0.0, 0.0], [12.0, 12.0]),
        ];
        let mut seed = 0u32;
        let mut ring = 0u32;
        for (kind, count, centre, area) in fleet {
            for _ in 0..count {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let fx = f64::from(seed >> 16) / 65_536.0 - 0.5;
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let fz = f64::from(seed >> 16) / 65_536.0 - 0.5;
                let (x, z) = if matches!(kind, "boat" | "plane") {
                    (
                        centre[0] + fx * area[0] * 1.6,
                        centre[1] + fz * area[1] * 1.6,
                    )
                } else {
                    // Arc de 220° du côté opposé au lac.
                    let angle = (f64::from(ring) / 72.0 - 0.5) * 220f64.to_radians();
                    ring += 1;
                    let radius = 82.0 + fx * 16.0;
                    (angle.cos() * radius, angle.sin() * radius)
                };
                let out = ai.call(
                    "vehicle_spawn",
                    json!({"kind": kind, "position": [x, 120.0, z], "yaw": fx * 360.0,
                           "bot": true, "area": area}),
                );
                assert!(out["id"].as_u64().is_some(), "{out}");
                spawned += 1;
            }
        }
        println!("{spawned} véhicules en tout");
        tx.send(("fleet", json!(spawned))).unwrap();
        thread::sleep(Duration::from_secs(DRIVE_SECS + 3));
        tx.send(("metrics", ai.call("server_metrics", json!({}))))
            .unwrap();
        tx.send(("humans", ai.call("list_players", json!({"bots": false}))))
            .unwrap();
        tx.send(("status", ai.call("vehicle_status", json!({}))))
            .unwrap();
        tx.send(("car", ai.call("vehicle_status", json!({"id": car["id"]}))))
            .unwrap();
    });

    let mut results: HashMap<&str, Value> = HashMap::new();
    let mut last = Instant::now();
    let mut last_frame = Instant::now();
    let deadline = Instant::now() + Duration::from_secs(150);
    let mut ready_at: Option<Instant> = None;
    // Fluidité pendant l'arrivée de la flotte, puis une fois qu'elle est chez les clients.
    let mut fleet_at: Option<Instant> = None;
    let mut arriving = [Smoothness::default(), Smoothness::default()];
    let mut smooth = [Smoothness::default(), Smoothness::default()];
    // Réponse : premier appui sur les gaz → première image où la prédiction bouge.
    let mut throttle_at: [Option<Instant>; 2] = [None, None];
    // Dernier choc de chaque véhicule, et corrections (nombre, pire écart) sans choc récent.
    let mut struck: HashMap<u32, Instant> = HashMap::new();
    let mut unexplained = [(0u64, 0.0f32); 2];
    let mut predicted_response: [Option<Duration>; 2] = [None, None];
    let mut server_response: [Option<Duration>; 2] = [None, None];
    let mut drive_start: [Option<Instant>; 2] = [None, None];
    while !ai.is_finished() {
        game.poll();
        // Un bot dévié peut couper la route d'un joueur : l'écart qui suit vient du choc,
        // décidé au serveur, pas de la prédiction.
        let world = &game.engine.world;
        if let Some(hits) = world.get_resource::<se_vehicle::VehicleHits>() {
            for e in hits.0.iter().flat_map(|h| [h.a, h.b]) {
                if let Some(id) = world.get::<se_net::NetId>(e) {
                    struck.insert(id.0, Instant::now());
                }
            }
        }
        let now = Instant::now();
        let dt = now - last;
        last = now;
        while let Ok((key, v)) = rx.try_recv() {
            if key == "ready" {
                println!("véhicules des joueurs créés : {v}");
                ready_at = Some(now);
            }
            if key == "fleet" {
                fleet_at = Some(now);
            }
            results.insert(key, v);
        }
        for (i, p) in players.iter_mut().enumerate() {
            let since = ready_at.map(|r| now - r);
            // Alice monte 0,5 s après la création ; Bob marche 3,2 s vers son cheval (12 m
            // devant lui, vers −Z) puis monte à 3,5 s (bouton `use` tenu 0,1 s).
            let use_at = Duration::from_millis(if i == 0 { 500 } else { 3500 });
            let driving = vehicles[i].vehicle().is_some();
            let input = match since {
                Some(s) if !driving && s >= use_at && s < use_at + Duration::from_millis(100) => {
                    MoveInput::default().with_buttons(BUTTON_USE)
                }
                Some(s) if i == 1 && !driving && s < Duration::from_millis(3200) => {
                    MoveInput::new(0, 1)
                }
                Some(s) if driving => {
                    let start = *drive_start[i].get_or_insert_with(|| {
                        println!(
                            "joueur {i} au volant de {:?} après {s:?}",
                            vehicles[i].vehicle()
                        );
                        now
                    });
                    let t = (now - start).as_secs_f32();
                    if t < 0.3 {
                        MoveInput::default()
                    } else {
                        // Chaque conducteur reste au milieu de la flotte, sur son propre
                        // cercle (rayon 12 m), à vitesse modérée.
                        let state = vehicles[i].predicted_state().unwrap_or_default();
                        let angle = t * 0.15 + i as f32 * 3.0;
                        let goal = Vec2::new(angle.cos(), angle.sin()) * 12.0
                            + Vec2::new(0.0, if i == 0 { 22.0 } else { -22.0 });
                        let here = Vec2::new(state.position.x, state.position.z);
                        let to = goal - here;
                        let desired = (-to.x).atan2(-to.y);
                        let error = se_vehicle::physics::wrap_angle(desired - state.yaw);
                        let steer = if error > 0.1 {
                            -1
                        } else if error < -0.1 {
                            1
                        } else {
                            0
                        };
                        if i == 0 {
                            let throttle = if state.ground_speed() > 16.0 { 0 } else { 1 };
                            drive_input(throttle, steer, 0)
                        } else {
                            // Cheval : galop tant qu'il a de l'endurance, sinon trot.
                            let sprint = if state.stamina > 0.3 {
                                BUTTON_SPRINT
                            } else {
                                0
                            };
                            drive_input(1, steer, sprint)
                        }
                    }
                }
                _ => MoveInput::default(),
            };
            if input.y != 0 && driving && throttle_at[i].is_none() {
                throttle_at[i] = Some(now);
            }
            p.update(dt, input);
            let before = vehicles[i].stats();
            vehicles[i].update(p, &ground, dt.as_secs_f32());
            let after = vehicles[i].stats();
            if after.corrections > before.corrections
                && !vehicles[i]
                    .vehicle()
                    .is_some_and(|id| just_struck(&struck, id))
            {
                unexplained[i].0 += after.corrections - before.corrections;
                unexplained[i].1 = unexplained[i].1.max(after.max_correction);
            }
            if let (Some(t0), None) = (throttle_at[i], predicted_response[i])
                && vehicles[i]
                    .predicted_state()
                    .is_some_and(|s| s.velocity.length() > 0.01)
            {
                predicted_response[i] = Some(now - t0);
            }
            if let (Some(t0), None, Some(control)) =
                (throttle_at[i], server_response[i], p.control())
                && se_vehicle::VehicleState::decode(&control.state.data)
                    .is_some_and(|s| s.velocity.length() > 0.01)
            {
                server_response[i] = Some(now - t0);
            }
        }
        if now - last_frame >= FRAME {
            // Machine d'essai en retard d'une image : tout ce qui est affiché saute d'un coup,
            // le réseau n'y est pour rien. Le relevé reprend un peu plus tard.
            if now - last_frame > FRAME * 3 / 2 {
                smooth
                    .iter_mut()
                    .chain(arriving.iter_mut())
                    .for_each(|s| s.last.clear());
            }
            last_frame = now;
            for (i, p) in players.iter_mut().enumerate() {
                p.sync_world(&mut mirrors[i], &registry);
                vehicles[i].sync_world(p, &mut mirrors[i], FRAME.as_secs_f32());
                if drive_start[i].is_some() {
                    let settled = fleet_at.is_some_and(|t| now - t > ARRIVAL);
                    let seen = if settled { &mut smooth } else { &mut arriving };
                    seen[i].observe(p, &mirrors[i], vehicles[i].vehicle(), &struck);
                }
            }
        }
        assert!(Instant::now() < deadline, "test trop long");
        thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    }
    ai.join().unwrap();
    while let Ok((key, v)) = rx.try_recv() {
        results.insert(key, v);
    }
    let _ = std::fs::remove_dir_all(&scratch);
    for p in &players {
        assert_eq!(p.state(), &ClientState::Connected);
    }
    let metrics = &results["metrics"];
    let humans = &results["humans"];
    let status = &results["status"];
    println!("latence simulée : {ONE_WAY:?} par sens, RTT ≈ 150 ms (± 5 ms de gigue)");
    println!("serveur : {metrics}");
    println!("joueurs : {humans}");
    println!(
        "véhicules : {} au total, {} occupants",
        status["total"], status["seated"]
    );
    println!("voiture d'Alice (serveur) : {}", results["car"]);

    // 100 véhicules dont 2 conduits par des clients, de sortes différentes.
    assert_eq!(status["total"], 100, "{status}");
    let kinds: Vec<VehicleKind> = vehicles
        .iter()
        .zip(&players)
        .map(|(v, p)| {
            let id = v.vehicle().expect("chaque joueur conduit");
            let value = p.entities()[&id].components["Vehicle"].clone();
            serde_json::from_value::<Vehicle>(value).unwrap().kind()
        })
        .collect();
    assert_eq!(kinds, vec![VehicleKind::Car, VehicleKind::Horse]);
    // Percutée à l'instant, elle peut être presque arrêtée.
    let bumped = vehicles[0]
        .vehicle()
        .is_some_and(|id| struck.contains_key(&id));
    assert!(
        bumped || results["car"]["speed_ms"].as_f64().unwrap() > 10.0,
        "la voiture roule côté serveur : {}",
        results["car"]
    );

    for i in 0..2 {
        let name = ["Alice (voiture)", "Bob (cheval)"][i];
        let stats = vehicles[i].stats();
        let drove = drive_start[i].map(|s| s.elapsed()).unwrap_or_default();
        println!(
            "{name} : conduite {drove:.1?}, réponse prédite {:?} / serveur {:?}, RTT mesuré {:.0} ms",
            predicted_response[i],
            server_response[i],
            players[i].rtt() * 1000.0
        );
        println!(
            "{name} : {} réconciliations, {} corrections (> 1 mm), écart max {:.4} m, {} pas rejoués",
            stats.reconciliations, stats.corrections, stats.max_correction, stats.replayed_steps
        );
        let s = &smooth[i];
        println!(
            "{name} voit : {} images × véhicule distant, {} figées, {} sauts, pas max {:.2} m",
            s.frames, s.frozen, s.jumps, s.max_step
        );
        assert!(drove >= Duration::from_secs(30), "{name} : {drove:?}");
        // Réponse immédiate : au plus deux ticks client (< RTT de 150 ms).
        let predicted = predicted_response[i].expect("la prédiction répond");
        assert!(
            predicted < Duration::from_millis(110),
            "{name} : {predicted:?}"
        );
        let server = server_response[i].expect("le serveur répond");
        assert!(server > predicted, "{name} : {server:?} vs {predicted:?}");
        // Physique déterministe : la prédiction colle au serveur.
        assert!(stats.reconciliations > 300, "{name} : {stats:?}");
        let (corrections, worst) = unexplained[i];
        println!("{name} : {corrections} corrections hors chocs");
        assert!(
            worst < 0.5
                || vehicles[i]
                    .vehicle()
                    .is_some_and(|id| struck.contains_key(&id)),
            "{name} : {worst} m, {stats:?}"
        );
        assert!(
            corrections * 10 <= stats.reconciliations,
            "{name} : {corrections} corrections hors chocs, {stats:?}"
        );
        // Distants fluides : aucune image figée ni saut.
        assert!(s.frames > 5_000, "{name} : {s:?}");
        // Compilé pour le débogage, le banc (serveur et deux clients sur un seul fil) prend
        // parfois un tick de retard : une image isolée sur 5 000 est tolérée.
        let tolerated = if cfg!(debug_assertions) {
            s.frames / 5_000
        } else {
            0
        };
        assert!(s.frozen <= tolerated, "{name} : {} images figées", s.frozen);
        assert_eq!(s.jumps, 0, "{name} : sauts");
        // Ni véhicules immobiles à l'écran qui rattrapent leur retard d'un bond.
        println!(
            "{name} pendant l'arrivée : {} images, {} figées, pas max {:.2} m",
            arriving[i].frames, arriving[i].frozen, arriving[i].max_step
        );
        for s in [&arriving[i], s] {
            assert!(s.max_step < 3.0, "{name} : bond de {} m", s.max_step);
        }
    }

    let f = |k: &str| metrics[k].as_f64().unwrap();
    for player in humans["players"].as_array().unwrap() {
        println!(
            "{} : {:.1} Ko/s, {} entités visibles",
            player["name"],
            player["bytes_per_sec"].as_f64().unwrap() / 1000.0,
            player["visible"]
        );
    }
    if cfg!(debug_assertions) {
        println!("(compilation de débogage : cadence et débit vérifiés seulement en --release)");
    } else {
        assert!(f("tick_rate_measured") > 19.0, "{metrics}");
        assert!(f("tick_ms_avg") < 10.0, "{metrics}");
        assert!(f("tick_ms_max") < 50.0, "{metrics}");
        assert!(f("kb_per_client_max") < 20.0, "{metrics}");
        for player in humans["players"].as_array().unwrap() {
            assert!(
                player["bytes_per_sec"].as_u64().unwrap() < 20_000,
                "{player}"
            );
        }
    }
}
