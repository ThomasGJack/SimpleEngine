//! Un décor immobile n'est pas remis en JSON à chaque passage, et tout changement (valeur,
//! ajout, retrait, déplacement) arrive quand même chez le joueur.

#![allow(clippy::unwrap_used)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use bevy_ecs::component::Component;
use bevy_ecs::world::World;
use glam::Vec3;
use se_ecs::{ComponentRegistry, Name, Transform3d};
use se_net::{ClientOptions, NetClient, NetServer, Replicated, ReplicationRegistry, ServerConfig};
use serde::{Deserialize, Serialize};

static READS: AtomicUsize = AtomicUsize::new(0);

fn count<S: serde::Serializer>(value: &u32, s: S) -> Result<S::Ok, S::Error> {
    READS.fetch_add(1, Ordering::Relaxed);
    s.serialize_u32(*value)
}

/// Composant qui compte ses mises en JSON.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Counted {
    #[serde(serialize_with = "count")]
    value: u32,
}

/// Présent pour que la pose exacte voyage, comme pour un vrai mur.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Wall {}

#[test]
fn a_still_scenery_is_read_once_and_every_change_arrives() {
    let mut registry = ComponentRegistry::with_base_components();
    registry.register::<Counted>("Counted").unwrap();
    registry.register::<Wall>("Collider3d").unwrap();
    let mut replication = ReplicationRegistry::base();
    replication.add("Counted", &registry).unwrap();
    replication.add("Collider3d", &registry).unwrap();
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        ..ServerConfig::default()
    };
    let mut server = NetServer::bind(&config, replication).unwrap();
    let mut world = World::new();
    let walls: Vec<_> = (0..200)
        .map(|i| {
            let at = Transform3d::from_xyz((i % 20) as f32, 0.0, (i / 20) as f32);
            let name = Name::new(format!("mur {i}"));
            world
                .spawn((name, at, Counted { value: 0 }, Wall {}, Replicated))
                .id()
        })
        .collect();
    let addr = server.local_addr().unwrap();
    let mut client = NetClient::connect(ClientOptions::new(addr, "Ana")).unwrap();
    let mut mirror = World::new();
    let mut last = Instant::now();
    let sent = AtomicUsize::new(0);
    let mut play = |world: &mut World, mirror: &mut World, ticks: u32| {
        for _ in 0..ticks {
            std::thread::sleep(Duration::from_millis(50));
            let dt = last.elapsed();
            last = Instant::now();
            server.receive(dt, world);
            server.apply_inputs(world, 0.05);
            // Le client relit aussi son miroir de temps en temps : seul le serveur compte ici.
            let before = READS.load(Ordering::Relaxed);
            server.send(world, &registry);
            sent.fetch_add(READS.load(Ordering::Relaxed) - before, Ordering::Relaxed);
            server.flush();
            client.update(dt, se_net::MoveInput::default());
            client.sync_world(mirror, &registry);
        }
    };
    let seen = |mirror: &mut World, wanted: &str| {
        let mut query = mirror.query::<(&Name, Option<&Counted>, &Transform3d)>();
        query
            .iter(mirror)
            .find(|(name, ..)| name.0 == wanted)
            .map(|(_, counted, t)| (counted.map(|c| c.value), t.translation))
    };

    play(&mut world, &mut mirror, 40);
    assert_eq!(
        seen(&mut mirror, "mur 7"),
        Some((Some(0), Vec3::new(7.0, 0.0, 0.0)))
    );
    let before = sent.load(Ordering::Relaxed);
    play(&mut world, &mut mirror, 20);
    assert_eq!(
        sent.load(Ordering::Relaxed) - before,
        0,
        "décor immobile relu"
    );

    world.get_mut::<Counted>(walls[7]).unwrap().value = 5;
    world.entity_mut(walls[8]).remove::<Counted>();
    world
        .get_mut::<Transform3d>(walls[9])
        .unwrap()
        .translation
        .x = 9.123_456;
    world.get_mut::<Name>(walls[10]).unwrap().0 = "porte".into();
    play(&mut world, &mut mirror, 25);
    assert!(sent.load(Ordering::Relaxed) - before <= 4, "trop relu");
    assert_eq!(seen(&mut mirror, "mur 7").unwrap().0, Some(5));
    assert_eq!(seen(&mut mirror, "mur 8").unwrap().0, None);
    assert_eq!(seen(&mut mirror, "mur 9").unwrap().1.x, 9.123_456);
    assert!(seen(&mut mirror, "porte").is_some());

    // Le client non plus ne relit pas son miroir quand rien n'y change ; ce qu'un script du
    // client a modifié revient à la valeur du serveur.
    play(&mut world, &mut mirror, 20);
    let before = READS.load(Ordering::Relaxed);
    play(&mut world, &mut mirror, 20);
    assert_eq!(READS.load(Ordering::Relaxed) - before, 0, "miroir relu");
    let mut query = mirror.query::<(&Name, &mut Counted)>();
    for (name, mut counted) in query.iter_mut(&mut mirror) {
        if name.0 == "mur 7" {
            counted.value = 99;
        }
    }
    play(&mut world, &mut mirror, 20);
    assert_eq!(seen(&mut mirror, "mur 7").unwrap().0, Some(5));

    world.entity_mut(walls[8]).insert(Counted { value: 3 });
    play(&mut world, &mut mirror, 12);
    assert_eq!(seen(&mut mirror, "mur 8").unwrap().0, Some(3));
}
