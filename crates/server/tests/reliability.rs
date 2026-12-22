//! Validation de la phase 111 sur le vrai serveur : une panique provoquée ne l'arrête pas
//! (le joueur reste connecté et se déplace), et la partie jouée, avec un joueur, de la
//! physique et des scripts, se rejoue sur un serveur neuf avec la même empreinte à chaque tick.

#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use bevy_ecs::world::World;
use se_core::{ReplayOptions, Session, Tick};
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use server::GameServer;

/// Système de jeu fautif : panique au tick demandé par la ressource de test.
fn buggy_shop(world: &mut World) {
    let tick = world.resource::<Tick>().0;
    assert!(tick < 40, "prix introuvable pour « épée »");
}

fn server() -> GameServer {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("server.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    let mut game = GameServer::new(&config).unwrap();
    game.engine.add_fixed_systems(buggy_shop);
    let n = se_core::load_scene(
        &mut game.engine.world,
        &game.engine.registry,
        assets.join("scenes/physics_500.sescene"),
    )
    .unwrap();
    assert!(n > 100);
    game
}

#[test]
fn a_panic_does_not_stop_the_server_and_the_session_replays() {
    let mut game = server();
    let addr = game.net.local_addr().unwrap();
    let mut client = NetClient::connect(ClientOptions::new(addr, "Zoé")).unwrap();
    // Le joueur arrive et bouge pendant l'enregistrement, lancé dès le départ.
    game.engine.start_recording(2_000, 7).unwrap();
    let right = MoveInput {
        x: 1,
        ..MoveInput::default()
    };
    let start = Instant::now();
    let mut last = start;
    while start.elapsed() < Duration::from_secs(4) || game.engine.tick_count() < 90 {
        assert!(start.elapsed() < Duration::from_secs(30), "serveur bloqué");
        game.poll();
        let dt = last.elapsed();
        last = Instant::now();
        client.update(dt, right);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(client.state(), &ClientState::Connected);
    let me = client.player().unwrap();
    assert!(client.display_transform(me).is_some());

    let faults = game.engine.faults();
    assert_eq!(faults.total(), 1, "{:?}", faults.iter().collect::<Vec<_>>());
    let fault = faults.last_of("buggy_shop").unwrap();
    assert_eq!((fault.tick, fault.disabled), (40, true));
    assert!(fault.message.contains("épée"), "{fault}");

    let text = game.engine.stop_recording().unwrap().to_json().unwrap();
    assert!(text.contains("Zoé"), "le joueur est dans la partie");
    // Relecture refusée ici : une vraie joueuse est connectée.
    let session = Session::from_json(&text, "essai").unwrap();
    let refused = game
        .engine
        .replay_session(&session, ReplayOptions::default())
        .unwrap_err()
        .to_string();
    assert!(refused.contains("joueur"), "{refused}");
    drop(game);

    // Sur un serveur neuf, la même partie : même empreinte à chaque tick, même panique.
    let mut lab = server();
    let report = lab
        .engine
        .replay_session(&session, ReplayOptions::default())
        .unwrap();
    assert!(report.divergence.is_none(), "{report:?}");
    assert_eq!(report.ticks, session.ticks.len());
    assert!(
        report
            .faults
            .iter()
            .any(|(tick, name, _)| name == "buggy_shop" && *tick == 40),
        "{report:?}"
    );
}
