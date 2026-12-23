//! Critère de la phase 170 : deux joueurs marchent dans une fusée qui monte vers l'orbite, vrai
//! serveur et vrais clients (l'un à 120 ms), sans que rien ne tremble ni que le serveur corrige.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use client::net_game::{NetOptions, NetSession};
use glam::DVec3;
use se_command::EntityId;
use se_ecs::Transform3d;
use se_net::{ClientState, LagSettings, MoveInput, ServerConfig};
use se_space::Spaceship;
use se_space::authoring::{fly_command, ship_command};
use serde_json::json;
use server::GameServer;

fn start() -> GameServer {
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("server3d.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    let dir = std::env::temp_dir().join(format!("se_space_net_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let scene = dir.join("base.sescene");
    let json = json!({ "version": 1, "entities": [
        { "components": { "Name": "sol",
            "Transform3d": { "translation": [0.0, -0.5, 0.0] },
            "Collider3d": { "shape": { "box": { "half_extents": [100.0, 0.5, 100.0] } } } } },
    ]});
    std::fs::write(&scene, json.to_string()).unwrap();
    config.scene = Some(scene);
    GameServer::new(&config).unwrap()
}

fn ship(world: &mut World) -> Option<Transform3d> {
    let mut q = world.query::<(&Transform3d, &Spaceship)>();
    q.iter(world).next().map(|(t, _)| *t)
}

/// Où `client` voit les deux joueurs, dans les axes du vaisseau, et l'altitude du vaisseau.
fn seen(client: &mut NetSession, other: u32) -> Option<(DVec3, DVec3, f64)> {
    let me = client.player_position_exact()?;
    let world = &mut client.engine.world;
    let vessel = ship(world)?;
    let entity: Entity = client.net.mirror_entities().find(|(id, _)| *id == other)?.1;
    let aboard = se_space::view::show_aboard(world);
    let place = world.get::<Transform3d>(entity).map(|t| t.position());
    let mine = se_space::view::shown_position(world, &Transform3d::at(me));
    aboard.leave(world);
    let mine = {
        // Déjà dans le vaisseau si l'affichage l'y a mis.
        mine.position()
    };
    let turn = vessel.quat().as_dquat().inverse();
    let inside = |p: DVec3| turn * (p - vessel.position());
    Some((inside(mine), inside(place?), vessel.position().y))
}

#[test]
fn two_players_walk_in_a_climbing_rocket() {
    // Après un gel de la machine, l'écran rattrape son retard et montre le marcheur un peu plus
    // vite : l'écart est alors normal. La scène est rejouée, et la dernière fois rien n'est excusé.
    for _ in 0..2 {
        match climb(Duration::from_millis(100)) {
            None => return,
            Some(gap) => eprintln!("machine figée {gap:?} pendant la montée : on recommence"),
        }
    }
    assert_eq!(climb(Duration::MAX), None);
}

/// Joue et vérifie la scène. Rien n'est vérifié, et l'arrêt est renvoyé, si la machine s'est figée
/// plus de `frozen` entre deux tours de boucle, une fois la fusée partie.
fn climb(frozen: Duration) -> Option<Duration> {
    let mut game = start();
    let address = game.net.local_addr().unwrap();
    let mut clients: Vec<NetSession> = [0, 120]
        .into_iter()
        .map(|ms| {
            let mut options = NetOptions::parse([
                "--connect".to_owned(),
                address.to_string(),
                "--headless".to_owned(),
            ])
            .unwrap();
            options.name = format!("astronaute{ms}");
            options.lag = LagSettings {
                latency: Duration::from_millis(ms),
                ..LagSettings::default()
            };
            NetSession::new(options).unwrap()
        })
        .collect();
    let run = |game: &mut GameServer, order: se_space::authoring::Plan| {
        let engine = &mut game.engine;
        order
            .command
            .apply_forward(&mut engine.world, &engine.registry)
            .unwrap();
        order.id
    };
    let plan = ship_command(
        &mut game.engine.world,
        serde_json::from_value(json!({ "kind": "rocket", "position": [20, 0, 0] })).unwrap(),
    )
    .unwrap();
    let rocket = run(&mut game, plan);

    let begin = Instant::now();
    let (mut last, mut launched) = (begin, None::<Instant>);
    // Par client : place des deux joueurs à bord, à chaque image.
    let mut tracks: [Vec<(f64, DVec3, DVec3)>; 2] = [Vec::new(), Vec::new()];
    let (mut climbed, mut fixed) = (0.0f64, 0);
    let mut settled: Option<[u64; 2]> = None;
    let mut longest = Duration::ZERO;
    while launched.is_none_or(|t| t.elapsed() < Duration::from_secs(14)) {
        assert!(begin.elapsed() < Duration::from_secs(40), "pas parti");
        game.poll();
        let players = game.net.viewers_info();
        let ready = clients
            .iter()
            .all(|c| c.net.state() == &ClientState::Connected);
        if launched.is_none() && players.len() == 2 && ready {
            for (i, p) in players.iter().enumerate() {
                let id = *game.engine.world.get::<EntityId>(p.entity).unwrap();
                let at = [0.8 - 1.6 * i as f32, -4.6, 0.0];
                let order = se_space::authoring::board_command(
                    &mut game.engine.world,
                    &serde_json::from_value(json!({ "id": id, "ship": rocket, "at": at })).unwrap(),
                )
                .unwrap();
                run(&mut game, order);
            }
            let order = fly_command(
                &mut game.engine.world,
                &serde_json::from_value(json!({ "id": rocket, "goal": "orbit" })).unwrap(),
            )
            .unwrap();
            run(&mut game, order);
            launched = Some(Instant::now());
        }
        let dt = last.elapsed();
        last = Instant::now();
        let time = launched.map_or(0.0, |t| t.elapsed().as_secs_f64());
        if time > 1.0 {
            longest = longest.max(dt);
        }
        for (i, client) in clients.iter_mut().enumerate() {
            // Le premier va et vient, le second reste debout.
            let walking = i == 0 && time > 4.0;
            let side = if ((time * 1.6) as u32).is_multiple_of(2) {
                1
            } else {
                -1
            };
            client.advance(dt, MoveInput::new(0, if walking { side } else { 0 }));
        }
        if time > 5.0 {
            settled.get_or_insert([0, 1].map(|i| clients[i].net.stats().corrections));
            let ids: Vec<u32> = clients.iter().map(|c| c.net.player().unwrap()).collect();
            for (i, client) in clients.iter_mut().enumerate() {
                let Some((me, other, height)) = seen(client, ids[1 - i]) else {
                    continue;
                };
                climbed = climbed.max(height);
                tracks[i].push((time, me, other));
                let world = &mut client.engine.world;
                let mut parts = world.query::<&se_space::SpacePart>();
                fixed = parts.iter(world).count();
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    if longest > frozen {
        return Some(longest);
    }
    println!("altitude {climbed:.0} m, {fixed} pièces reçues");
    assert!(climbed > 300.0 && fixed > 20, "{climbed} m, {fixed} pièces");
    for (who, track) in tracks.iter().enumerate() {
        assert!(track.len() > 200, "client {who} : {} images", track.len());
        // Celui qui reste debout ne bouge pas d'un cheveu dans le vaisseau.
        let still = |t: &(f64, DVec3, DVec3)| if who == 0 { t.2 } else { t.1 };
        let walker = |t: &(f64, DVec3, DVec3)| if who == 0 { t.1 } else { t.2 };
        let first = still(&track[0]);
        let shake = (track.iter())
            .map(|t| still(t).distance(first))
            .fold(0.0, f64::max);
        // Celui qui marche avance sans à-coup : jamais plus vite que sa vitesse.
        let mut jerk = 0.0f64;
        let mut walked = 0.0;
        for pair in track.windows(2) {
            let step = walker(&pair[1]).distance(walker(&pair[0]));
            walked += step;
            jerk = jerk.max(step - 7.0 * (pair[1].0 - pair[0].0));
        }
        let fixes = clients[who].net.stats().corrections - settled.unwrap()[who];
        println!(
            "client {who} : debout, bouge de {:.3} mm ; en marche, {walked:.1} m, à-coup {:.1} mm ; {fixes} corrections",
            shake * 1000.0,
            jerk.max(0.0) * 1000.0,
        );
        assert_eq!(fixes, 0, "client {who} corrigé en vol");
        assert!(shake < 0.001, "client {who} : tremble de {shake} m");
        assert!(
            walked > 5.0 && jerk < 0.03,
            "client {who} : {walked} m, {jerk} m"
        );
    }
    None
}
