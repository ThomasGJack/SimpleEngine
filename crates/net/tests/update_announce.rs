//! Phase 13 : annonce d'une mise à jour du cœur (compte à rebours), puis message de
//! redémarrage reçu par tous les joueurs avant l'arrêt du serveur. Vrais sockets UDP.

#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use bevy_ecs::world::World;
use se_ecs::ComponentRegistry;
use se_net::{
    ClientOptions, ClientState, MoveInput, NetClient, NetServer, ReplicationRegistry, ServerConfig,
};

fn pump(server: &mut NetServer, world: &mut World, clients: &mut [NetClient], last: &mut Instant) {
    std::thread::sleep(Duration::from_millis(5));
    let now = Instant::now();
    let dt = now - *last;
    *last = now;
    server.receive(dt, world);
    server.apply_inputs(world, dt.as_secs_f32());
    server.send(world, &ComponentRegistry::with_base_components());
    for c in clients.iter_mut() {
        c.update(dt, MoveInput::default());
    }
}

#[test]
fn players_see_countdown_then_restart_notice() {
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        ..ServerConfig::default()
    };
    let mut server = NetServer::bind(&config, ReplicationRegistry::base()).unwrap();
    let addr = server.local_addr().unwrap();
    let mut world = World::new();
    let mut clients: Vec<NetClient> = (0..3)
        .map(|i| NetClient::connect(ClientOptions::new(addr, format!("j{i}"))).unwrap())
        .collect();
    let mut last = Instant::now();
    let start = Instant::now();
    while !clients.iter().all(|c| c.state() == &ClientState::Connected) {
        pump(&mut server, &mut world, &mut clients, &mut last);
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "connexion trop lente"
        );
    }
    assert!(clients.iter().all(|c| c.update_notice().is_none()));

    assert_eq!(server.announce_update(20.0, "version 0.2"), 3);
    let start = Instant::now();
    while !clients.iter().all(|c| c.update_notice().is_some()) {
        pump(&mut server, &mut world, &mut clients, &mut last);
        assert!(start.elapsed() < Duration::from_secs(5));
    }
    for c in &clients {
        let n = c.update_notice().unwrap();
        assert!(!n.restarting);
        assert!(
            (n.seconds_left() - 20.0).abs() < 1.5,
            "{}",
            n.seconds_left()
        );
        assert!(
            n.text().contains("dans 20 s") || n.text().contains("dans 19 s"),
            "{}",
            n.text()
        );
        assert!(n.text().contains("version 0.2"));
    }

    assert_eq!(server.announce_restart("version 0.2"), 3);
    let start = Instant::now();
    while !clients
        .iter()
        .all(|c| c.update_notice().is_some_and(|n| n.restarting))
    {
        pump(&mut server, &mut world, &mut clients, &mut last);
        assert!(start.elapsed() < Duration::from_secs(5));
    }
    assert!(
        clients[0]
            .update_notice()
            .unwrap()
            .text()
            .contains("Reconnexion automatique")
    );
    server.shutdown();
}
