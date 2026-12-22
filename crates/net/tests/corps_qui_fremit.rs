//! Un corps posé frémit sans fin de quelques microns (résidu du calcul des contacts). Il compte
//! comme arrêté : sa pose exacte arrive chez le joueur, puis plus rien n'est envoyé.

#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use bevy_ecs::component::Component;
use bevy_ecs::world::World;
use glam::Vec3;
use se_ecs::{ComponentRegistry, Name, Transform3d};
use se_net::{ClientOptions, NetClient, NetServer, Replicated, ReplicationRegistry, ServerConfig};
use serde::{Deserialize, Serialize};

#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Wall {}

#[test]
fn a_quivering_body_counts_as_stopped() {
    let mut registry = ComponentRegistry::with_base_components();
    registry.register::<Wall>("Collider3d").unwrap();
    let mut replication = ReplicationRegistry::base();
    replication.add("Collider3d", &registry).unwrap();
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        ..ServerConfig::default()
    };
    let mut server = NetServer::bind(&config, replication).unwrap();
    let mut world = World::new();
    let body = world
        .spawn((
            Name::new("caisse"),
            Transform3d::from_xyz(2.0, 0.5, 1.0),
            Wall {},
            Replicated,
        ))
        .id();
    let mut client =
        NetClient::connect(ClientOptions::new(server.local_addr().unwrap(), "Ana")).unwrap();
    let mut mirror = World::new();
    let mut last = Instant::now();
    let mut tilts = 0;
    for tick in 0..100 {
        std::thread::sleep(Duration::from_millis(50));
        let dt = last.elapsed();
        last = Instant::now();
        // Elle tombe jusqu'au tick 50, puis frémit.
        let mut pose = world.get_mut::<Transform3d>(body).unwrap();
        let shiver = if tick % 2 == 0 { 1.0 } else { -1.0 };
        pose.rotation = if tick < 50 {
            Vec3::new(30.0 - 0.6 * tick as f32, 20.0, 0.0)
        } else {
            Vec3::new(0.0513 + 0.0004 * shiver, 20.0, 0.0302 - 0.0004 * shiver)
        };
        pose.translation.y = 0.5 + 0.000_01 * shiver;
        server.receive(dt, &mut world);
        server.apply_inputs(&mut world, 0.05);
        server.send(&mut world, &registry);
        server.flush();
        let before = server.bytes_sent_last_tick();
        server.send_tilts(&world, |_, _| false);
        if tick >= 60 && server.bytes_sent_last_tick() > before {
            tilts += 1;
        }
        client.update(dt, se_net::MoveInput::default());
        client.sync_world(&mut mirror, &registry);
    }
    assert_eq!(
        tilts, 0,
        "l'orientation d'un corps arrêté est encore envoyée"
    );
    let right = *world.get::<Transform3d>(body).unwrap();
    let mut query = mirror.query::<(&Name, &Transform3d)>();
    let (_, seen) = query
        .iter(&mirror)
        .find(|(name, _)| name.0 == "caisse")
        .unwrap();
    let turn = (seen.rotation - right.rotation).abs().max_element();
    assert!(
        turn < 0.01,
        "{:?} au serveur, {:?} affiché",
        right.rotation,
        seen.rotation
    );
}
