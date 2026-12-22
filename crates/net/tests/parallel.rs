//! Les paquets des spectateurs sont préparés sur plusieurs fils : le résultat est le même
//! qu'avec un seul.

#![allow(clippy::unwrap_used)]

use std::time::Duration;

use bevy_ecs::world::World;
use glam::Vec2;
use se_ecs::ComponentRegistry;
use se_net::{NetServer, ReplicationRegistry, ServerConfig};

/// Octets et entités envoyés à chaque bot, tick par tick.
fn sent(threads: usize) -> Vec<(u32, usize, u64, u64)> {
    se_core::set_worker_threads(threads);
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        bot_area: Vec2::splat(60.0),
        ..ServerConfig::default()
    };
    let registry = ComponentRegistry::with_base_components();
    let mut server = NetServer::bind(&config, ReplicationRegistry::base()).unwrap();
    let mut world = World::new();
    server.spawn_bots(&mut world, 120);
    let mut out = Vec::new();
    for _ in 0..60 {
        server.receive(Duration::from_millis(50), &mut world);
        server.apply_inputs(&mut world, 0.05);
        server.send(&mut world, &registry);
        out.extend(server.viewer_stats(&world).iter().map(|v| {
            (
                v.bytes_per_sec,
                v.visible,
                v.bandwidth.entity_updates_per_sec,
                v.bandwidth.raw_bytes_per_sec,
            )
        }));
    }
    out
}

#[test]
fn one_or_many_threads_send_the_same_packets() {
    let one = sent(1);
    assert!(
        one.iter().any(|v| v.0 > 1000 && v.1 > 100),
        "{:?}",
        one.last()
    );
    assert_eq!(one, sent(4));
    assert_eq!(one, sent(7));
}
