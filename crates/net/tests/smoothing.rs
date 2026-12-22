//! Validation de la phase 140 : avec 5 % de pertes et 50 ms de variation, aucun saut visible
//! des autres joueurs. Vraies sockets UDP sur 127.0.0.1, en temps réel.

#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use bevy_ecs::world::World;
use se_ecs::ComponentRegistry;
use se_net::probe::{NetProbe, NetProbeReport, NetProbeSettings};
use se_net::{LagSettings, NetServer, ReplicationRegistry, ServerConfig, SmoothingSettings};

/// Serveur nu à 20 Hz pendant l'essai.
fn probe(lag: LagSettings, seconds: u64) -> (NetServer, NetProbeReport) {
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        ..ServerConfig::default()
    };
    let mut server = NetServer::bind(&config, ReplicationRegistry::base()).unwrap();
    let (mut world, registry) = (World::new(), ComponentRegistry::with_base_components());
    let probe = NetProbe::start(NetProbeSettings {
        server: server.local_addr().unwrap(),
        name: "Essai".into(),
        lag,
        duration: Duration::from_secs(seconds),
        connect_tokens: None,
    })
    .unwrap();
    let step = Duration::from_millis(50);
    let mut next = Instant::now();
    loop {
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
        next += step;
        server.receive(step, &mut world);
        server.apply_inputs(&mut world, step.as_secs_f32());
        server.send(&mut world, &registry);
        if let Some(result) = probe.poll() {
            return (server, result.unwrap());
        }
    }
}

#[test]
fn bad_connection_shows_no_jump() {
    let lag = LagSettings {
        latency: Duration::from_millis(60),
        jitter: Duration::from_millis(50),
        loss: 0.05,
    };
    let (_, report) = probe(lag, 20);
    println!("{report:#?}");
    assert!(report.passed(), "{:?}", report.seen);
    let health = report.health.unwrap();
    assert!(health.delay_ms > 120.0 && health.delay_ms < 205.0);
    assert!(
        health.loss_percent > 1.0 && health.loss_percent < 12.0,
        "{health:?}"
    );
    // Sans la phase 140, la même connexion fait sauter le marcheur.
    let old = &report.without_smoothing;
    assert!(old.jumps + old.freezes > 5, "{old:?}");
}

#[test]
fn good_connection_keeps_the_short_delay_and_settings_change_live() {
    let lag = LagSettings {
        latency: Duration::from_millis(20),
        ..LagSettings::default()
    };
    let (mut server, report) = probe(lag, 4);
    assert!(report.passed(), "{report:?}");
    let health = report.health.unwrap();
    assert!((health.delay_ms - 100.0).abs() < 15.0, "{health:?}");
    assert_eq!(health.loss_percent, 0.0);
    let wrong = SmoothingSettings {
        max_delay_ms: 10.0,
        ..SmoothingSettings::default()
    };
    assert!(server.set_smoothing(wrong).is_err());
    server
        .set_smoothing(SmoothingSettings::fixed(150.0))
        .unwrap();
    assert_eq!(server.config().smoothing.max_delay_ms, 150.0);
}
