//! Validation de la phase 100 (Élan 3, réseau) : **1000 bots dans une ville 3D** générée
//! (`se_populate`, 800 m, mobilier urbain répliqué) + 4 vrais clients UDP qui s'y promènent.
//!
//! Critères : chaque vrai joueur reçoit **moins de 20 Ko/s** et le tick serveur reste **sous
//! son budget** (50 ms à 20 Hz). La qualité est vérifiée en même temps : les clients
//! connaissent les entités de leur zone d'intérêt et les bots proches sont affichés au bon
//! endroit (écart moyen avec la position du serveur).
//!
//! `cargo test --release -p server --test bandwidth_city -- --nocapture`
//! (en débogage : 250 bots et une ville plus petite, pour garder la CI rapide).
//! `SE_PHASE100_OUT=dossier` écrit le rapport `bandwidth_city.json`.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use glam::Vec2;
use se_ecs::Transform3d;
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, NetId, Replicated, ServerConfig};
use se_populate::{City, CityParams, default_kit, register_populate_components};
use serde_json::{Map, Value, json};
use server::GameServer;

fn args(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

fn tool(game: &mut GameServer, name: &str, a: Value) -> Value {
    let (content, _) = server::mcp::call(game, name, &args(a)).unwrap();
    match &content[0] {
        se_mcp::ToolContent::Json(v) => v.clone(),
        other => panic!("JSON attendu : {other:?}"),
    }
}

/// Fait tourner serveur et clients ; renvoie l'écart moyen (m) entre la position affichée
/// des bots à moins de 40 m de chaque joueur et leur position sur le serveur.
fn run_for(game: &mut GameServer, players: &mut [NetClient], seconds: f64) -> f64 {
    let end = Instant::now() + Duration::from_secs_f64(seconds);
    let mut last = Instant::now();
    let mut t = 0.0f32;
    let mut error_sum = 0.0f64;
    let mut error_n = 0u64;
    let mut sample_at = Instant::now() + Duration::from_millis(500);
    while Instant::now() < end {
        game.poll();
        let now = Instant::now();
        let dt = now - last;
        last = now;
        t += dt.as_secs_f32();
        for (i, p) in players.iter_mut().enumerate() {
            // Deux joueurs marchent (en rond, en allers-retours), un tourne sur place, un
            // reste immobile.
            let input = match i {
                0 => MoveInput::new(
                    (t * 0.5).cos().signum() as i8,
                    (t * 0.5).sin().signum() as i8,
                ),
                1 => MoveInput::new(
                    0,
                    if (t as u32 / 3).is_multiple_of(2) {
                        1
                    } else {
                        -1
                    },
                ),
                2 => MoveInput::new(
                    [1, 0, -1, 0][(t as usize) % 4],
                    [0, 1, 0, -1][(t as usize) % 4],
                ),
                _ => MoveInput::default(),
            };
            p.update(dt, input);
        }
        if now >= sample_at {
            sample_at = now + Duration::from_millis(500);
            let server: BTreeMap<u32, Vec2> = {
                let mut q = game
                    .engine
                    .world
                    .query::<(&NetId, &Transform3d, &Replicated)>();
                q.iter(&game.engine.world)
                    .map(|(id, t, _)| (id.0, Vec2::new(t.translation.x, -t.translation.z)))
                    .collect()
            };
            for p in players.iter() {
                let Some(me) = p.player().and_then(|id| server.get(&id)) else {
                    continue;
                };
                for (id, pos) in &server {
                    if Some(*id) == p.player() || pos.distance(*me) > 40.0 {
                        continue;
                    }
                    if let Some(shown) = p.display_pose(*id) {
                        error_sum += f64::from(shown.transform.translation.distance(*pos));
                        error_n += 1;
                    }
                }
            }
        }
        std::thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    }
    if error_n == 0 {
        0.0
    } else {
        error_sum / error_n as f64
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn city_1000_bots_under_20_kb_per_player() {
    let release = !cfg!(debug_assertions);
    let (bots, city_size) = if release { (1000, 800.0) } else { (250, 300.0) };
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("server3d.seserver")).unwrap();
    assert!(config.is_3d());
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    config.scene = None;
    config.spawn = Vec2::ZERO;
    // Les bots se promènent dans la partie centrale de la ville (320 m de côté) (la plus dense).
    config.bot_area = Vec2::splat(city_size * 0.2);
    config.slots = 16;
    let mut game = GameServer::new(&config).unwrap();

    // Ville générée : son mobilier (lampadaires, arbres, bancs, fontaines…) est répliqué
    // comme les objets d'un jeu ; les bâtiments et le sol sont dans la scène du client.
    let kit = default_kit();
    let city = City::generate(
        &CityParams {
            seed: 65,
            size: [city_size, city_size],
            ..CityParams::default()
        },
        &kit,
    )
    .unwrap();
    register_populate_components(&mut game.engine.registry).unwrap();
    let mut replicated_props = 0usize;
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for components in city.entities(&kit).unwrap() {
        let kind = components
            .get("CityPiece")
            .and_then(|p| p.get("kind"))
            .and_then(Value::as_str)
            .unwrap_or("autre")
            .to_owned();
        *kinds.entry(kind.clone()).or_default() += 1;
        let prop = matches!(
            kind.as_str(),
            "lamp" | "tree" | "bench" | "fountain" | "vegetation" | "prop" | "bin" | "car"
        );
        let mut entity = game.engine.world.spawn_empty();
        for (name, value) in components {
            if game.engine.registry.contains(&name) {
                game.engine
                    .registry
                    .insert(&mut entity, &name, value)
                    .unwrap();
            }
        }
        if prop {
            entity.insert(Replicated);
            replicated_props += 1;
        }
    }
    println!("ville {city_size} m : {kinds:?} ; {replicated_props} objets répliqués");

    let udp = game.net.local_addr().unwrap();
    let mut players: Vec<NetClient> = ["Alice", "Bob", "Chloé", "Driss"]
        .iter()
        .map(|name| NetClient::connect(ClientOptions::new(udp, *name)).unwrap())
        .collect();
    run_for(&mut game, &mut players, 1.0);
    let added = tool(&mut game, "spawn_bots", json!({ "n": bots }));
    assert_eq!(added["bots"], bots);
    // Arrivée de la foule (apparitions étalées), puis mesure sur un régime établi.
    run_for(&mut game, &mut players, 8.0);
    let warm = game.metrics();
    let error = run_for(&mut game, &mut players, 8.0);
    let report = tool(
        &mut game,
        "bandwidth_report",
        json!({ "limit": 4, "bots": false }),
    );
    let all = tool(&mut game, "bandwidth_report", json!({ "limit": 1 }));
    let metrics = game.metrics();
    let humans = tool(&mut game, "list_players", json!({ "bots": false }));

    println!(
        "--- ville 3D : {bots} bots + {} vrais clients ---",
        players.len()
    );
    println!(
        "vrais joueurs : moyenne {:.2} Ko/s, max {:.2} Ko/s ; tous les clients (bots compris) : moyenne {:.2} Ko/s",
        report["kb_per_client_avg"], report["kb_per_client_max"], all["kb_per_client_avg"]
    );
    println!(
        "tick : moyenne {:.2} ms, max {:.2} ms (régime établi : {} dépassements sur {} ticks)",
        metrics.tick_ms_avg,
        metrics.tick_ms_max,
        metrics.tick_overruns - warm.tick_overruns,
        metrics.ticks - warm.ticks
    );
    println!("écart moyen d'affichage des bots à moins de 40 m : {error:.3} m");
    for p in &players {
        println!(
            "{} connaît {} entités",
            p.player().unwrap_or(0),
            p.entities().len()
        );
    }
    println!("détail : {report}");
    println!("joueurs : {humans}");
    if let Ok(dir) = std::env::var("SE_PHASE100_OUT") {
        let out = json!({
            "bots": bots,
            "city_size_m": city_size,
            "replicated_props": replicated_props,
            "report": report,
            "tick_ms_avg": metrics.tick_ms_avg,
            "tick_ms_max": metrics.tick_ms_max,
            "display_error_m": error,
            "known": players.iter().map(|p| p.entities().len()).collect::<Vec<_>>(),
        });
        std::fs::write(format!("{dir}/bandwidth_city.json"), out.to_string()).unwrap();
    }

    for p in &players {
        assert_eq!(p.state(), &ClientState::Connected);
        // Zone d'intérêt peuplée (bots + mobilier) : le client n'est pas affamé.
        assert!(p.entities().len() > 50, "{}", p.entities().len());
    }
    let kb = |r: &Value, k: &str| r[k].as_f64().unwrap();
    // Critère de la phase : < 20 Ko/s pour chaque vrai joueur.
    assert!(kb(&report, "kb_per_client_max") < 20.0, "{report}");
    // Affichage fidèle : interpolation ≈ 100 ms dans le passé à 3 m/s (≈ 0,3 m) plus la
    // quantification ; un client affamé dépasserait largement.
    assert!(error < 1.0, "écart moyen {error} m");
    if release {
        // Tick sous le budget de 50 ms (20 Hz) en moyenne sur le régime établi.
        assert!(metrics.tick_ms_avg < 50.0, "{metrics:?}");
    }
}
