//! Validation de la phase 34 : **3000 bots sur 3 serveurs, en traversant les frontières
//! sans coupure**.
//!
//! 1. `bots_cross_three_shards` : 3 zones (un `GameServer` complet chacune, avec son port
//!    UDP), 1000 bots voyageurs par zone qui vont de point en point dans tout le monde. À
//!    chaque tick : chaque bot appartient à exactement un shard, aucun ne saute de plus de
//!    vitesse × dt, et le tick de chaque shard reste < 50 ms. Beaucoup de transferts.
//! 2. `real_client_crosses_border` : un vrai client UDP marche vers l'est et traverse deux
//!    frontières : il change de serveur (message `transfer`) sans jamais quitter l'état
//!    `Connected`, sans saut de sa position affichée, et voit les fantômes de l'autre côté.
//!
//! Les seuils de temps ne sont exigés qu'en `--release` (en debug, 300 bots) :
//! `cargo test --release -p server --test shard -- --nocapture`.

#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::time::{Duration, Instant};

use glam::Vec2;
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use se_shard::ClusterMap;
use server::cluster::LockstepCluster;

const RELEASE: bool = !cfg!(debug_assertions);

fn base_config(speed: f32) -> ServerConfig {
    ServerConfig {
        player_speed: speed,
        ..ServerConfig::default()
    }
}

#[test]
fn bots_cross_three_shards() {
    let (per_zone, ticks, width, height) = if RELEASE {
        (1000, 1200, 600.0, 1500.0)
    } else {
        (100, 120, 150.0, 150.0)
    };
    let speed = 10.0;
    // 3 bandes verticales (en release 600 × 1500 m : même densité que le test de charge
    // de la phase 9) ; fantômes à 20 m des frontières, hystérésis 4 m.
    let mut map = ClusterMap::strips(3, width, height).unwrap();
    map.ghost_margin = 20.0;
    let mut cluster = LockstepCluster::new(map, &base_config(speed)).unwrap();
    cluster.spawn_travelers(per_zone, 7);
    let total = per_zone * 3;
    let dt = 1.0 / cluster.zones[0].net.config().tick_rate as f32;
    let max_step = speed * dt * std::f32::consts::SQRT_2.max(1.0) + 1e-3;

    let mut last: HashMap<u32, (usize, Vec2)> = HashMap::new();
    let mut zone_changes = 0u64;
    let mut max_jump = 0.0f32;
    let mut work_max = [0.0f64; 3];
    let mut work_sum = [0.0f64; 3];
    let begin = Instant::now();
    for tick in 0..ticks {
        let work = cluster.step();
        for (i, w) in work.iter().enumerate() {
            let ms = w.as_secs_f64() * 1000.0;
            work_sum[i] += ms;
            // Les premiers ticks (caches froids) ne comptent pas dans le maximum.
            if tick >= 5 {
                work_max[i] = work_max[i].max(ms);
            }
        }
        let owned = cluster.owned();
        let mut seen: HashMap<u32, usize> = HashMap::with_capacity(owned.len());
        for (zone, v) in &owned {
            assert!(!v.arriving, "un bot ne devrait jamais être « attendu »");
            if let Some(other) = seen.insert(v.net_id, *zone) {
                panic!(
                    "tick {tick} : bot {} possédé par les shards {other} et {zone}",
                    v.net_id
                );
            }
            if let Some((prev_zone, prev)) = last.get(&v.net_id) {
                let jump = prev.distance(v.position);
                max_jump = max_jump.max(jump);
                assert!(
                    jump <= max_step,
                    "tick {tick} : bot {} a sauté de {jump:.3} m (max {max_step:.3}) entre {prev_zone} et {zone}",
                    v.net_id
                );
                if prev_zone != zone {
                    zone_changes += 1;
                }
            }
            last.insert(v.net_id, (*zone, v.position));
        }
        assert_eq!(
            seen.len(),
            total,
            "tick {tick} : {} bots possédés au lieu de {total}",
            seen.len()
        );
    }
    let elapsed = begin.elapsed().as_secs_f64();
    let stats: Vec<_> = cluster
        .zones
        .iter()
        .map(|g| g.shard.as_ref().unwrap().stats())
        .collect();
    let transfers: u64 = stats.iter().map(|s| s.transfers_out).sum();
    let received: u64 = stats.iter().map(|s| s.transfers_in).sum();
    let ghosts: usize = cluster
        .zones
        .iter()
        .map(|g| g.shard.as_ref().unwrap().ghost_count())
        .sum();
    let link_bytes = cluster.host.hub.bytes();
    println!("phase 34 — {total} bots, 3 shards, {ticks} ticks ({elapsed:.1} s réelles)");
    for (i, g) in cluster.zones.iter().enumerate() {
        println!(
            "  {} : {} bots possédés, {} fantômes, tick moyen {:.2} ms, max {:.2} ms, transferts +{} -{}",
            g.shard.as_ref().unwrap().name(),
            g.net.bot_count(),
            g.shard.as_ref().unwrap().ghost_count(),
            work_sum[i] / ticks as f64,
            work_max[i],
            stats[i].transfers_in,
            stats[i].transfers_out
        );
    }
    println!(
        "  transferts : {transfers} envoyés, {received} reçus, {zone_changes} changements de shard observés ; \
         saut max {max_jump:.3} m (limite {max_step:.3}) ; {ghosts} fantômes ; lien {:.1} Ko/s",
        link_bytes as f64 / 1024.0 / (ticks as f64 * f64::from(dt))
    );
    assert_eq!(transfers, received, "transfert perdu en route");
    assert_eq!(
        transfers, zone_changes,
        "chaque transfert = un changement de shard"
    );
    assert!(ghosts > 0, "aucun fantôme près des frontières");
    let min_transfers = if RELEASE { 1000 } else { 10 };
    assert!(
        transfers >= min_transfers,
        "{transfers} transferts : au moins {min_transfers} attendus"
    );
    if RELEASE {
        for (i, max) in work_max.iter().enumerate() {
            assert!(*max < 50.0, "shard {i} : tick max {max:.2} ms ≥ 50 ms");
        }
    }
}

fn displayed(client: &NetClient) -> Option<Vec2> {
    Some(client.display_transform(client.player()?)?.translation)
}

#[test]
fn real_client_crosses_border() {
    // 3 bandes de 40 m : le client apparaît au centre de la zone ouest (x = -40) et marche
    // vers l'est à 6 m/s ; il franchit x = -16 puis x = 24 (frontières + hystérésis).
    let speed = 6.0;
    let mut map = ClusterMap::strips(3, 40.0, 40.0).unwrap();
    map.ghost_margin = 12.0;
    let mut base = base_config(speed);
    base.bind = std::net::IpAddr::from([127, 0, 0, 1]);
    let mut cluster = LockstepCluster::new(map, &base).unwrap();
    // Quelques bots immobiles de l'autre côté de la frontière : vus en fantômes.
    for game in &mut cluster.zones {
        game.net.spawn_bots(&mut game.engine.world, 3);
    }
    let addr = cluster.zones[0].net.local_addr().unwrap();
    // Chaque zone tourne un demi-tick après la précédente, comme des serveurs séparés : le
    // client transféré se présente avant que son état soit arrivé.
    std::thread::sleep(Duration::from_millis(350));
    for game in &mut cluster.zones {
        game.poll();
        std::thread::sleep(Duration::from_millis(25));
    }
    let mut client = NetClient::connect(ClientOptions::new(addr, "marcheur")).unwrap();

    let start = Instant::now();
    let mut last = Instant::now();
    let mut connected = false;
    let mut prev: Option<Vec2> = None;
    let mut max_step = 0.0f32;
    let mut frames = 0u32;
    let mut servers = Vec::new();
    let mut saw_ghost = false;
    loop {
        std::thread::sleep(Duration::from_millis(4));
        for game in &mut cluster.zones {
            game.poll();
        }
        let now = Instant::now();
        let dt = now - last;
        last = now;
        let input = if connected {
            MoveInput::new(1, 0)
        } else {
            MoveInput::default()
        };
        client.update(dt, input);
        if client.state() == &ClientState::Connected && displayed(&client).is_some() {
            connected = true;
        }
        if connected {
            assert_eq!(
                client.state(),
                &ClientState::Connected,
                "le client a quitté l'état Connected pendant la traversée"
            );
            let p = displayed(&client).expect("position affichée perdue");
            if let Some(q) = prev {
                let step = q.distance(p);
                max_step = max_step.max(step);
                // Lissage compris : jamais plus de 3× le déplacement normal d'une image.
                let limit = speed * dt.as_secs_f32() * 3.0 + 0.05;
                assert!(
                    step <= limit,
                    "saut de {step:.3} m en {:.1} ms (limite {limit:.3}) à x = {:.2}, transferts {}",
                    dt.as_secs_f64() * 1000.0,
                    p.x,
                    client.transfers()
                );
            }
            prev = Some(p);
            frames += 1;
            if servers.last() != Some(&client.server_addr()) {
                servers.push(client.server_addr());
            }
            let player = client.player();
            saw_ghost |= client
                .entities()
                .keys()
                .any(|id| Some(*id) != player && *id >= 3 * se_net::NET_ID_STRIDE);
            if p.x > 30.0 {
                break;
            }
        }
        assert!(
            start.elapsed() < Duration::from_secs(40),
            "délai dépassé : état {:?}, x = {:?}, transferts {}",
            client.state(),
            displayed(&client).map(|p| p.x),
            client.transfers()
        );
    }
    let stats = client.stats();
    println!(
        "client UDP : {} transferts, serveurs {servers:?}, {frames} images, pas max {max_step:.3} m, \
         {} corrections (max {:.3} m), {} reconnexions, fantômes vus : {saw_ghost}",
        client.transfers(),
        stats.corrections,
        stats.max_correction,
        client.reconnects()
    );
    assert_eq!(client.transfers(), 2, "deux frontières franchies");
    assert_eq!(servers.len(), 3, "trois serveurs successifs");
    assert_eq!(
        client.reconnects(),
        0,
        "aucune reconnexion (transfert invisible)"
    );
    assert!(
        saw_ghost,
        "les bots de la zone est auraient dû être vus en fantômes"
    );
    let owner: Vec<usize> = cluster
        .owned()
        .into_iter()
        .filter(|(_, v)| !v.bot)
        .map(|(z, _)| z)
        .collect();
    assert_eq!(
        owner,
        vec![2],
        "le joueur appartient à la zone est seulement"
    );
    client.disconnect();
}

fn tool(
    game: &mut server::GameServer,
    name: &str,
    args: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let args = args.as_object().cloned().unwrap_or_default();
    let (content, _summary) = server::mcp::call(game, name, &args)?;
    match content.into_iter().next() {
        Some(se_mcp::ToolContent::Json(v)) => Ok(v),
        _ => Ok(serde_json::Value::Null),
    }
}

/// Les outils MCP du sharding pilotent le cluster : état, transfert, couche, instance.
#[test]
fn mcp_tools_drive_cluster() {
    use serde_json::json;
    let mut map = ClusterMap::strips(3, 100.0, 100.0).unwrap();
    map.ghost_margin = 10.0;
    map.instances.idle_close_secs = 60.0;
    let mut base = base_config(4.0);
    base.bind = std::net::IpAddr::from([127, 0, 0, 1]);
    let mut cluster = LockstepCluster::new(map, &base).unwrap();
    for _ in 0..25 {
        cluster.step();
    }
    let shards = tool(&mut cluster.zones[0], "list_shards", json!({})).unwrap();
    assert_eq!(shards["shards"].as_array().unwrap().len(), 3, "{shards}");

    // Un bot immobile (cerveau standard) de la zone 0 part dans la zone 2.
    let id = {
        let g = &mut cluster.zones[0];
        g.net.spawn_bots(&mut g.engine.world, 1)[0]
    };
    let err = tool(
        &mut cluster.zones[0],
        "transfer_player",
        json!({ "id": id, "shard": "nord" }),
    )
    .unwrap_err();
    assert!(err.contains("nord") && err.contains("zone_1"), "{err}");
    let report = tool(
        &mut cluster.zones[0],
        "transfer_player",
        json!({ "id": id, "shard": "zone_2", "position": [100.0, 0.0] }),
    )
    .unwrap();
    assert_eq!(report["to"], "zone_2");
    cluster.step();
    let owner: Vec<usize> = cluster
        .owned()
        .into_iter()
        .filter(|(_, v)| v.net_id == id)
        .map(|(z, _)| z)
        .collect();
    assert_eq!(owner, vec![2]);

    // Couche : changée par son propriétaire, refusée ailleurs avec une erreur claire.
    let layer = tool(
        &mut cluster.zones[2],
        "set_layer",
        json!({ "id": id, "layer": 3 }),
    )
    .unwrap();
    assert_eq!(layer["previous"], 0);
    let err = tool(
        &mut cluster.zones[1],
        "set_layer",
        json!({ "id": 1, "layer": 3 }),
    )
    .unwrap_err();
    assert!(err.contains("identifiants existants"), "{err}");

    // Instance : créée à la demande, le bot y va puis revient à la fermeture.
    let info = tool(
        &mut cluster.zones[2],
        "create_instance",
        json!({ "name": "donjon" }),
    )
    .unwrap();
    assert!(
        info["addr"].as_str().unwrap().starts_with("127.0.0.1:"),
        "{info}"
    );
    tool(
        &mut cluster.zones[2],
        "transfer_player",
        json!({ "id": id, "shard": "donjon" }),
    )
    .unwrap();
    let start = Instant::now();
    let mut closed = false;
    loop {
        cluster.step();
        std::thread::sleep(Duration::from_millis(20));
        let back = cluster
            .owned()
            .into_iter()
            .any(|(z, v)| z == 0 && v.net_id == id);
        if back {
            break;
        }
        if !closed {
            match tool(
                &mut cluster.zones[2],
                "close_instance",
                json!({ "name": "donjon", "return_to": "zone_0" }),
            ) {
                Ok(_) => closed = true,
                Err(e) => assert!(e.contains("donjon"), "{e}"),
            }
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "le bot n'est pas revenu de l'instance"
        );
    }
    let metrics = tool(&mut cluster.zones[0], "shard_metrics", json!({})).unwrap();
    assert!(
        metrics["stats"]["transfers_in"].as_u64().unwrap() >= 1,
        "{metrics}"
    );
    // L'instance vide se ferme seule : elle quitte le cluster.
    let start = Instant::now();
    while cluster.host.hub.members().contains(&"donjon".to_owned()) {
        cluster.step();
        std::thread::sleep(Duration::from_millis(20));
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "instance pas fermée"
        );
    }
    cluster.host.shutdown();
}
