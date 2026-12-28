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

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::HashMap;
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use glam::{Vec2, Vec3};
use se_command::CommandHistory;
use se_ecs::{ComponentRegistry, Transform3d};
use se_mcp::{McpConfig, McpLog, McpServer, RunState};
use se_net::{
    ClientOptions, ClientState, LagSettings, MoveInput, NetClient, ServerConfig, SmoothingSettings,
};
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
const DISPLAY_DELAY_MS: f32 = 150.0;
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

/// Fluidité des véhicules distants vus par un client.
#[derive(Debug, Default)]
struct Smoothness {
    /// (déplacement de l'image précédente, de l'image courante) par véhicule.
    last: HashMap<u32, (Vec3, f32, f32, u32)>,
    /// Durée de l'image précédente et de l'image courante.
    lasted: [Duration; 2],
    frames: u64,
    frozen: u64,
    jumps: u64,
    max_step: f32,
}

impl Smoothness {
    /// Relève la pose affichée de chaque véhicule distant, `lasted` après l'image d'avant. Une image est « figée » si le
    /// véhicule ne bouge pas alors qu'il bougeait à l'image d'avant et à celle d'après ; un
    /// « saut » est un déplacement 4 fois plus grand que ses voisins (et > 0,3 m).
    fn observe(
        &mut self,
        client: &NetClient,
        mirror: &se_ecs::world::World,
        own: Option<u32>,
        lasted: Duration,
    ) {
        let mut seen = Vec::new();
        // Une image de 50 ms montre trois pas d'un coup : un avion à 60 m/s y avance de 3 m sans
        // aucun bond. Le chemin fait pendant ce retard, à l'allure d'avant, ne compte pas.
        let [before, current] = self.lasted;
        let late = current.saturating_sub(FRAME).as_secs_f32() / before.max(FRAME).as_secs_f32();
        for (net_id, remote) in client.entities() {
            if Some(*net_id) == own || !remote.components.contains_key("Vehicle") {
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
                        // Le chemin d'une image en retard ne compte pas non plus ici : 48 ms
                        // montrent déjà trois fois le pas ordinaire.
                        let usual = d_prev.max(d_next);
                        if *d_cur > 0.3 && *d_cur - usual * late > 4.0 * usual {
                            self.jumps += 1;
                            println!(
                                "saut du véhicule {net_id} : {d_prev} → {d_cur} → {d_next} m, images de {before:?}, {current:?} et {lasted:?}"
                            );
                        }
                        self.max_step = self.max_step.max(*d_cur - *d_prev * late);
                    }
                    *d_prev = *d_cur;
                    *d_cur = d_next;
                    *last_p = p;
                    *age += 1;
                }
            }
        }
        self.last.retain(|id, _| seen.contains(id));
        self.lasted = [current, lasted];
    }
}

/// Une part de la flotte : sorte ou exemple de l'atelier, nombre, centre et demi-zone (m).
type Squad = (&'static str, usize, [f64; 2], [f64; 2]);

/// Deux bancs en même temps se voleraient le processeur.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

#[test]
fn hundred_vehicles_smooth_at_150_ms() {
    smooth_at_150_ms(
        "terre et mer",
        false,
        &[
            ("car", 36, [0.0, 0.0], [8.0, 8.0]),
            ("moto", 16, [0.0, 0.0], [8.0, 8.0]),
            ("boat", 14, [-105.0, 0.0], [35.0, 35.0]),
            ("plane", 12, [40.0, 0.0], [80.0, 80.0]),
            ("horse", 20, [0.0, 0.0], [8.0, 8.0]),
        ],
    );
}

/// Phase 169 : **100 aéronefs**, chacun simulé pièce par pièce, autour des mêmes joueurs.
#[test]
fn hundred_aircraft_smooth_at_150_ms() {
    let sky = [150.0, 150.0];
    smooth_at_150_ms(
        "aéronefs",
        true,
        &[
            ("avion", 40, [0.0, 0.0], sky),
            ("avion-de-ligne", 8, [0.0, 0.0], sky),
            ("planeur", 12, [0.0, 0.0], sky),
            ("helicoptere", 24, [0.0, 0.0], sky),
            ("drone", 14, [0.0, 0.0], sky),
        ],
    );
}

/// `built` : la flotte vient des exemples de l'atelier (« moto » existe aussi en simple sorte).
fn smooth_at_150_ms(label: &str, built: bool, fleet: &[Squad]) {
    let _alone = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    println!("== {label}");
    let fleet = fleet.to_vec();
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
    let scratch = std::env::temp_dir().join(format!(
        "se_vehicles_{}_{}",
        std::process::id(),
        label.len()
    ));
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
            options.smoothing = Some(SmoothingSettings::fixed(DISPLAY_DELAY_MS));
            NetClient::connect(options).unwrap()
        })
        .collect();
    let mut registry = ComponentRegistry::with_base_components();
    register_vehicle_components(&mut registry).unwrap();
    let mut mirrors: Vec<se_ecs::world::World> =
        (0..2).map(|_| se_ecs::world::World::new()).collect();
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
        // chacun de ceux qui roulent a sa case autour des joueurs, pour mesurer ici la
        // fluidité du réseau seule. Les chocs : `voitures_realistes.rs`.
        let mut spawned = 2;
        // Un modèle de l'atelier : écrit une fois, posé autant de fois qu'il faut.
        for (kind, ..) in &fleet {
            if built {
                ai.call("vehicle_design", json!({"name": kind, "example": kind}));
            }
        }
        let mut seed = 0u32;
        // Cases de 28 m, de la plus proche à la plus lointaine, hors du centre et du lac.
        let mut cells: Vec<[f64; 2]> = (-1..=12)
            .flat_map(|i| (-12..=12).map(move |j| [f64::from(i) * 28.0, f64::from(j) * 28.0]))
            .filter(|[x, z]| x.hypot(*z) > 68.0)
            .collect();
        cells.sort_by(|a, b| a[0].hypot(a[1]).total_cmp(&b[0].hypot(b[1])));
        let mut cells = cells.into_iter();
        for (kind, count, centre, area) in fleet {
            for _ in 0..count {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let fx = f64::from(seed >> 16) / 65_536.0 - 0.5;
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let fz = f64::from(seed >> 16) / 65_536.0 - 0.5;
                let (x, z) = if built || matches!(kind, "boat" | "plane") {
                    (
                        centre[0] + fx * area[0] * 1.6,
                        centre[1] + fz * area[1] * 1.6,
                    )
                } else {
                    let cell = cells.next().unwrap();
                    (cell[0] + fx * 6.0, cell[1] + fz * 6.0)
                };
                let mut wish = json!({"position": [x, 120.0, z], "yaw": fx * 360.0,
                                      "bot": true, "area": area});
                if built {
                    wish["type"] = json!(format!("vehicles/{kind}.sevehicle"));
                    // Étagés : les chocs en vol ne sont pas mesurés ici.
                    wish["position"][1] = json!(80 + spawned * 4);
                } else {
                    wish["kind"] = json!(kind);
                }
                let out = ai.call("vehicle_spawn", wish);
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
    let mut predicted_response: [Option<Duration>; 2] = [None, None];
    let mut server_response: [Option<Duration>; 2] = [None, None];
    let mut drive_start: [Option<Instant>; 2] = [None, None];
    // Début de l'appui sur `use` : compté depuis la première image qui l'envoie, pour qu'un
    // arrêt de la machine à cet instant ne fasse pas sauter l'appui.
    let mut use_start: [Option<Instant>; 2] = [None, None];
    let mut late_frames = 0;
    while !ai.is_finished() {
        game.poll();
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
                Some(s)
                    if !driving
                        && s >= use_at
                        && now - *use_start[i].get_or_insert(now) < Duration::from_millis(100) =>
                {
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
                            + Vec2::new(0.0, if i == 0 { 32.0 } else { -32.0 });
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
            vehicles[i].update(p, &ground, dt.as_secs_f32());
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
            // Fil du banc arrêté le temps de plusieurs images : tous les véhicules avancent
            // d'autant à l'image suivante, sans que le réseau y soit pour rien.
            let lasted = now - last_frame;
            if lasted > 3 * FRAME {
                late_frames += 1;
                for s in smooth.iter_mut().chain(&mut arriving) {
                    s.last.clear();
                }
            }
            last_frame = now;
            for (i, p) in players.iter_mut().enumerate() {
                p.sync_world(&mut mirrors[i], &registry);
                vehicles[i].sync_world(p, &mut mirrors[i], FRAME.as_secs_f32());
                if drive_start[i].is_some() {
                    let settled = fleet_at.is_some_and(|t| now - t > ARRIVAL);
                    let seen = if settled { &mut smooth } else { &mut arriving };
                    seen[i].observe(p, &mirrors[i], vehicles[i].vehicle(), lasted);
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
    println!("images du banc en retard : {late_frames}");
    assert!(
        late_frames < 20,
        "machine trop chargée : {late_frames} images en retard"
    );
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
    assert!(
        results["car"]["speed_ms"].as_f64().unwrap() > 10.0,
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
        assert!(stats.max_correction < 0.5, "{name} : {stats:?}");
        assert!(
            stats.corrections * 10 <= stats.reconciliations,
            "{name} : {stats:?}"
        );
        // Distants fluides : aucune image figée ni saut.
        assert!(s.frames > 10_000, "{name} : {s:?}");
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
