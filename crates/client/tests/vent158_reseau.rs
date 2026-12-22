//! Critère de la phase 158 : deux clients, l'un proche et l'autre à 120 ms, voient la même
//! rafale que le serveur, au même tick et au même endroit, derrière un mur comme à découvert.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use client::net_game::{NetOptions, NetSession};
use glam::Vec3;
use se_core::Engine;
use se_ecs::{Environment, Transform3d, WindSource, WindSourceKind};
use se_net::{LagSettings, MoveInput, NetServer, Replicated, ReplicationRegistry, ServerConfig};
use se_physics::{Collider3d, ColliderShape3d, Physics3dConfig};
use se_wind::{WindConfig, WindField, install_wind};

/// À découvert, derrière le mur, devant le ventilateur.
const POINTS: [Vec3; 3] = [
    Vec3::new(0.0, 2.0, 20.0),
    Vec3::new(4.0, 1.0, 0.0),
    Vec3::new(-15.0, 1.0, 13.0),
];

fn server() -> (Engine, NetServer) {
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    engine.world.insert_resource(WindConfig {
        mark_scenery: true,
        ..WindConfig::default()
    });
    install_wind(&mut engine);
    se_physics::add_physics3d_systems(&mut engine, Physics3dConfig::default());
    engine.world.spawn(Environment {
        wind: [12.0, 0.0],
        ..Environment::default()
    });
    for (center, size) in [
        ([0.0, -0.5, 0.0], [60.0, 1.0, 60.0]),
        ([0.0, 1.5, 0.0], [0.2, 3.0, 16.0]),
    ] {
        engine.world.spawn((
            Transform3d::from_xyz(center[0], center[1], center[2]),
            Collider3d::new(ColliderShape3d::Box {
                half_extents: Vec3::from(size) / 2.0,
            }),
            Replicated,
        ));
    }
    engine.world.spawn((
        Transform3d::from_xyz(-15.0, 1.0, 10.0),
        WindSource::new(WindSourceKind::Fan),
        Replicated,
    ));
    let mut replication = ReplicationRegistry::base();
    for name in ["Collider3d", "WindBlocker", "WindSource"] {
        replication.add(name, &engine.registry).unwrap();
    }
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        ..ServerConfig::default()
    };
    (engine, NetServer::bind(&config, replication).unwrap())
}

fn measure(engine: &Engine) -> Option<[Vec3; 3]> {
    let field = engine.world.get_resource::<WindField>()?;
    Some(POINTS.map(|p| field.at(p)))
}

#[test]
fn two_clients_see_the_same_gust() {
    let (mut engine, mut net) = server();
    let address = net.local_addr().unwrap();
    let mut clients: Vec<NetSession> = [0, 120]
        .into_iter()
        .map(|ms| {
            let mut options = NetOptions::parse([
                "--connect".to_owned(),
                address.to_string(),
                "--headless".to_owned(),
            ])
            .unwrap();
            options.name = format!("vent{ms}");
            options.lag = LagSettings {
                latency: Duration::from_millis(ms),
                ..LagSettings::default()
            };
            NetSession::new(options).unwrap()
        })
        .collect();
    // Vent du serveur à chaque tick, et vent vu par chaque client au tick affiché.
    let mut truth: BTreeMap<u32, [Vec3; 3]> = BTreeMap::new();
    let mut seen: [Vec<(f64, [Vec3; 3])>; 2] = [Vec::new(), Vec::new()];
    let step = engine.step();
    let begin = Instant::now();
    let mut last = begin;
    let mut late = Duration::ZERO;
    while begin.elapsed() < Duration::from_secs(8) {
        let dt = last.elapsed();
        last = Instant::now();
        net.receive(dt, &mut engine.world);
        late += dt;
        while late >= step {
            late -= step;
            net.apply_inputs(&mut engine.world, step.as_secs_f32());
            engine.tick();
            net.send(&mut engine.world, &engine.registry);
            net.sync_environment(&mut engine.world, step.as_secs_f32());
            if let Some(wind) = measure(&engine) {
                truth.insert(net.tick(), wind);
            }
        }
        for client in net.drain_events() {
            if let se_net::ServerEvent::PlayerJoined { client_id, .. } = client {
                net.send_environment(client_id, &mut engine.world);
            }
        }
        for (client, seen) in clients.iter_mut().zip(&mut seen) {
            client.advance(dt, MoveInput::default());
            // Le temps de recevoir le décor et de calculer la carte des abris.
            if begin.elapsed() > Duration::from_secs(5)
                && let (Some(tick), Some(wind)) =
                    (client.net.display_tick(), measure(&client.engine))
            {
                seen.push((tick, wind));
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    for (who, seen) in seen.iter().enumerate() {
        assert!(seen.len() > 50, "client {who} : {} mesures", seen.len());
        let mut worst = [0.0f32; 3];
        let (mut low, mut high) = (f32::MAX, 0.0f32);
        for (tick, wind) in seen {
            let (before, part) = (tick.floor() as u32, tick.fract() as f32);
            let (Some(a), Some(b)) = (truth.get(&before), truth.get(&(before + 1))) else {
                continue;
            };
            for i in 0..3 {
                worst[i] = worst[i].max(a[i].lerp(b[i], part).distance(wind[i]));
            }
            low = low.min(wind[0].length());
            high = high.max(wind[0].length());
        }
        println!("client {who} : vent de {low:.2} à {high:.2} m/s, écart maximal {worst:?} m/s");
        assert!(high - low > 0.5, "aucune rafale : {low} à {high}");
        assert!(worst.iter().all(|w| *w < 0.1), "client {who} : {worst:?}");
    }
    let sheltered = seen[1].last().unwrap().1;
    assert!(sheltered[1].length() < 0.5 * sheltered[0].length());
    assert!(sheltered[2].z > 5.0, "{sheltered:?}");
}
