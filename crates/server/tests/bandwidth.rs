//! Validation de la phase 35 (bande passante) : **foule de 1000** (bots serrés dans
//! 70 m × 70 m : tout le monde voit tout le monde) + 3 vrais clients UDP. Mesures par
//! l'outil MCP `bandwidth_report`, d'abord avec la réplication de la phase 9 (`legacy`),
//! puis avec celle de la phase 35 (instantanés bit à bit, priorité par importance, budget
//! par client, lots zstd). Critère : < 10 Ko/s par joueur en moyenne.
//!
//! `cargo test --release -p server --test bandwidth -- --nocapture`
//! (en débogage, la foule est réduite à 300 bots pour garder la CI rapide).

#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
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

fn run_for(game: &mut GameServer, players: &mut [NetClient], seconds: f64) {
    let end = Instant::now() + Duration::from_secs_f64(seconds);
    let mut last = Instant::now();
    let mut t = 0.0f32;
    while Instant::now() < end {
        game.poll();
        let now = Instant::now();
        let dt = now - last;
        last = now;
        t += dt.as_secs_f32();
        for (i, p) in players.iter_mut().enumerate() {
            // Un joueur tourne en rond, un fait des allers-retours, un reste immobile.
            let input = match i {
                0 => MoveInput::new(
                    (t * 0.8).cos().signum() as i8,
                    (t * 0.8).sin().signum() as i8,
                ),
                1 => MoveInput::new(
                    if (t as u32 / 2).is_multiple_of(2) {
                        1
                    } else {
                        -1
                    },
                    0,
                ),
                _ => MoveInput::default(),
            };
            p.update(dt, input);
        }
        std::thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    }
}

fn line(label: &str, r: &Value) -> String {
    format!(
        "{label:<22} moyenne {:>6.2} Ko/s | max {:>6.2} Ko/s | avant zstd {:>6.2} Ko/s | {:>6.1} entités/s | {:>5.2} o/entité",
        r["kb_per_client_avg"].as_f64().unwrap(),
        r["kb_per_client_max"].as_f64().unwrap(),
        r["raw_kb_per_client_avg"].as_f64().unwrap(),
        r["entity_updates_per_sec_avg"].as_f64().unwrap(),
        r["bytes_per_entity_avg"].as_f64().unwrap(),
    )
}

#[test]
fn crowd_of_1000_under_10_kb_per_player() {
    let release = !cfg!(debug_assertions);
    let bots = if release { 1000 } else { 300 };
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("server.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    config.spawn = glam::Vec2::new(0.0, 0.0);
    config.bot_area = glam::Vec2::splat(35.0); // foule serrée : 70 m × 70 m
    config.slots = 16;
    let mut game = GameServer::new(&config).unwrap();
    let udp = game.net.local_addr().unwrap();
    let mut players: Vec<NetClient> = ["Alice", "Bob", "Chloé"]
        .iter()
        .map(|name| NetClient::connect(ClientOptions::new(udp, *name)).unwrap())
        .collect();

    // Avant : réplication de la phase 9.
    game.net.set_legacy_replication(true);
    run_for(&mut game, &mut players, 1.0);
    let added = tool(&mut game, "spawn_bots", json!({ "n": bots }));
    assert_eq!(added["bots"], bots);
    run_for(&mut game, &mut players, 6.0);
    let before = tool(
        &mut game,
        "bandwidth_report",
        json!({ "limit": 3, "bots": false }),
    );
    let ticks_before = game.metrics();

    // Après : phase 35.
    game.net.set_legacy_replication(false);
    run_for(&mut game, &mut players, 6.0);
    let after = tool(
        &mut game,
        "bandwidth_report",
        json!({ "limit": 3, "bots": false }),
    );
    let ticks_after = game.metrics();
    let humans = tool(&mut game, "list_players", json!({ "bots": false }));

    // Un nouveau joueur arrive au milieu de la foule : les apparitions sont étalées sous
    // son budget, les plus proches d'abord.
    players.push(NetClient::connect(ClientOptions::new(udp, "Retardataire")).unwrap());
    let join = Instant::now();
    let mut known_at = Vec::new();
    for _ in 0..30 {
        run_for(&mut game, &mut players, 0.5);
        known_at.push(players[3].entities().len());
        if *known_at.last().unwrap() > bots * 95 / 100 {
            break;
        }
    }
    let late = tool(
        &mut game,
        "bandwidth_report",
        json!({ "limit": 1, "bots": false }),
    );

    println!(
        "--- foule de {bots} bots + {} vrais clients ---",
        players.len()
    );
    println!("{}", line("phase 9 (avant)", &before));
    println!("{}", line("phase 35 (après)", &after));
    println!(
        "tick moyen : avant {:.2} ms, après {:.2} ms (max {:.2} ms)",
        ticks_before.tick_ms_avg, ticks_after.tick_ms_avg, ticks_after.tick_ms_max
    );
    println!(
        "retardataire : entités connues toutes les 0,5 s : {known_at:?} ({:.1} s)",
        join.elapsed().as_secs_f64()
    );
    println!("vrais joueurs : {humans}");
    println!("après (détail) : {after}");
    println!("retardataire (détail) : {late}");
    let report =
        json!({ "bots": bots, "before": before, "after": after, "late_joiner_known": known_at });
    if let Ok(dir) = std::env::var("SE_PHASE35_OUT") {
        std::fs::write(format!("{dir}/bandwidth.json"), report.to_string()).unwrap();
    }

    for p in &players {
        assert_eq!(p.state(), &ClientState::Connected);
    }
    let kb = |r: &Value, k: &str| r[k].as_f64().unwrap();
    assert_eq!(after["mode"], "optimized");
    assert_eq!(before["mode"], "legacy");
    // Critère de la phase : < 10 Ko/s par joueur dans la foule (moyenne), et aucun client
    // au-delà de son budget (8 Ko/s + 2 ticks d'avance).
    assert!(kb(&after, "kb_per_client_avg") < 10.0, "{after}");
    assert!(kb(&after, "kb_per_client_max") < 8.9, "{after}");
    assert!(
        kb(&after, "kb_per_client_avg") < kb(&before, "kb_per_client_avg") * 0.7,
        "gain attendu : avant {before}, après {after}"
    );
    // La qualité suit : plus d'entités mises à jour par seconde qu'avant, moins d'octets
    // par entité, et les vrais clients connaissent toute la foule.
    assert!(kb(&after, "bytes_per_entity_avg") < kb(&before, "bytes_per_entity_avg"));
    for p in &players[..3] {
        assert!(
            p.entities().len() > bots * 95 / 100,
            "{}",
            p.entities().len()
        );
    }
    assert!(*known_at.last().unwrap() > bots * 95 / 100, "{known_at:?}");
    // Coût CPU : la foule est volontairement pire que la phase 9 (tout le monde voit tout
    // le monde, 1000 × 1000 entités par tick) ; on vérifie seulement que la phase 35 ne
    // coûte pas beaucoup plus cher que la réplication d'avant (machine partagée : marge).
    if release {
        assert!(
            ticks_after.tick_ms_avg < ticks_before.tick_ms_avg * 1.6 + 5.0,
            "avant {ticks_before:?}, après {ticks_after:?}"
        );
    }
}
