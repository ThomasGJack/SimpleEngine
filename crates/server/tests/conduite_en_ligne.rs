//! Au volant et à côté du conducteur, en ligne, avec 100 ms d'aller-retour : la voiture ne se
//! fait recaler ni en roulant, ni en heurtant une voiture garée, et le passager reste assis.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy_ecs::entity::Entity;
use client::net_game::{NetOptions, NetSession};
use glam::{DVec3, Vec2};
use se_command::entity_by_id;
use se_net::{MoveInput, NetId, Player, ServerConfig};
use se_vehicle::controls::drive_input;
use se_vehicle::workshop::{Place, Wish, edit};
use se_vehicle::{VehicleState, enter_vehicle};
use server::GameServer;

/// Distance (m) entre la voiture conduite et la voiture garée devant elle.
const AHEAD: f32 = 45.0;

fn car(game: &mut GameServer, name: &str, z: f32) -> Entity {
    let wish = Wish {
        text: Some("une berline de 1 500 kg à traction".to_owned()),
        ..Wish::default()
    };
    let place = Place {
        name: name.to_owned(),
        // Hors du décor de la scène.
        at: Vec2::new(0.3, z),
        ..Place::default()
    };
    let world = &mut game.engine.world;
    let (command, id) = edit::create_command(world, wish.design().unwrap().0, &place).unwrap();
    command.apply_forward(world, &game.engine.registry).unwrap();
    entity_by_id(world, id).unwrap()
}

fn avatar(game: &mut GameServer, name: &str) -> Option<Entity> {
    let world = &mut game.engine.world;
    world
        .query::<(Entity, &Player)>()
        .iter(world)
        .find(|(_, p)| p.name == name)
        .map(|(e, _)| e)
}

#[test]
fn the_driver_is_not_pulled_back_and_the_passenger_stays_seated() {
    // Une machine qui se fige prive le serveur des commandes du conducteur : l'écart est alors
    // normal. La scène est rejouée, et la dernière fois rien n'est excusé.
    for _ in 0..2 {
        match drive(Duration::from_millis(100)) {
            None => return,
            Some(gap) => eprintln!("machine figée {gap:?} pendant la route : on recommence"),
        }
    }
    assert_eq!(drive(Duration::MAX), None);
}

/// Joue et vérifie la scène. Rien n'est vérifié, et l'arrêt est renvoyé, si la machine s'est figée
/// plus de `frozen` entre deux images de la route.
fn drive(frozen: Duration) -> Option<Duration> {
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let scratch = std::env::temp_dir().join(format!("se_conduite_{}", std::process::id()));
    let mut config = ServerConfig::load(assets.join("server3d.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    let mut game = GameServer::new(&config).unwrap();
    let address = game.net.local_addr().unwrap().to_string();
    let mut clients: Vec<NetSession> = ["Alice", "Bob"]
        .iter()
        .map(|name| {
            let cache = scratch.join(name);
            let args = [
                "--connect",
                &address,
                "--name",
                name,
                "--assets",
                &assets.to_string_lossy(),
                "--resource-cache",
                &cache.to_string_lossy(),
                "--latency-ms",
                "50",
                "--jitter-ms",
                "5",
            ];
            NetSession::new(NetOptions::parse(args.map(str::to_owned)).unwrap()).unwrap()
        })
        .collect();
    let driven = car(&mut game, "Conduite", 400.0);
    let parked = car(&mut game, "Garée", 400.0 - AHEAD);
    let start = Instant::now();
    let mut last = start;
    let mut seated: Option<Instant> = None;
    let mut counted = None;
    let (mut nearest, mut farthest) = (f64::MAX, 0.0f64);
    let mut top = 0.0f32;
    let mut longest = Duration::ZERO;
    loop {
        game.poll();
        if last.elapsed() >= Duration::from_millis(14) {
            let dt = last.elapsed();
            last = Instant::now();
            let since = seated.map_or(0.0, |s| s.elapsed().as_secs_f32());
            if seated.is_some() {
                longest = longest.max(dt);
            }
            // Bob garde une touche enfoncée : un passager ne marche pas.
            let forward = drive_input(1, 0, 0);
            let gas = if since > 1.0 {
                forward
            } else {
                MoveInput::default()
            };
            clients[0].frame(dt, gas);
            clients[1].frame(dt, forward);
            if let Some(s) = clients[0].vehicles.predicted_state() {
                top = top.max(s.velocity.length());
            }
            if since > 1.0 {
                let bob = &clients[1].net;
                counted.get_or_insert(bob.stats().corrections);
                let vehicle = game.engine.world.get::<NetId>(driven).unwrap().0;
                let feet = |id| bob.display_pose(id).unwrap().feet();
                let gap: DVec3 = feet(bob.player().unwrap()) - feet(vehicle);
                nearest = nearest.min(gap.length());
                farthest = farthest.max(gap.length());
            }
        }
        if seated.is_none()
            && start.elapsed() > Duration::from_secs(2)
            && let (Some(alice), Some(bob)) = (avatar(&mut game, "Alice"), avatar(&mut game, "Bob"))
        {
            let world = &mut game.engine.world;
            enter_vehicle(world, alice, driven, Some(0)).unwrap();
            enter_vehicle(world, bob, driven, Some(1)).unwrap();
            seated = Some(Instant::now());
        }
        if seated.is_some_and(|s| s.elapsed() > Duration::from_secs(11)) {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(40), "test trop long");
        std::thread::sleep(Duration::from_millis(1));
    }
    let _ = std::fs::remove_dir_all(&scratch);
    if longest > frozen {
        return Some(longest);
    }
    let stats = clients[0].vehicles.stats();
    let world = &game.engine.world;
    let pushed = 400.0 - AHEAD - world.get::<VehicleState>(parked).unwrap().position.z;
    println!("{top:.1} m/s, voiture garée poussée de {pushed:.1} m, {stats:?}");
    println!("passager entre {nearest:.3} et {farthest:.3} m du centre de la voiture");
    assert!(top > 8.0 && pushed > 1.0, "{top} m/s, {pushed} m");
    assert!(stats.reconciliations > 150, "{stats:?}");
    assert!(stats.max_correction < 0.2, "{stats:?}");
    // Assis : à la même place de la voiture, aux arrondis du réseau près.
    assert!(farthest - nearest < 0.1, "de {nearest} à {farthest} m");
    let own = clients[1].net.stats();
    assert_eq!(Some(own.corrections), counted, "{own:?}");
    assert_eq!(clients[0].net.stats().max_correction, 0.0);
    None
}
