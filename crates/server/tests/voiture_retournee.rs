//! En ligne, avec 100 ms d'aller-retour : le conducteur d'une voiture sur le toit tient R, et le
//! serveur la remet sur ses roues au même endroit. Un appui bref ne fait rien.

#![allow(clippy::unwrap_used)]

use std::collections::HashSet;
use std::f32::consts::PI;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy_ecs::entity::Entity;
use client::net_game::{NetOptions, NetSession};
use client::net_input::player_input;
use client::winit::keyboard::KeyCode;
use glam::Vec2;
use se_command::entity_by_id;
use se_net::{Player, ServerConfig};
use se_vehicle::righting::is_overturned;
use se_vehicle::workshop::{Place, Wish, edit};
use se_vehicle::{Vehicle, VehicleState, enter_vehicle};
use server::GameServer;

fn run(game: &mut GameServer, client: &mut NetSession, seconds: f32, keys: &[KeyCode]) {
    let held: HashSet<KeyCode> = keys.iter().copied().collect();
    let start = Instant::now();
    let mut last = start;
    while start.elapsed().as_secs_f32() < seconds {
        game.poll();
        if last.elapsed() >= Duration::from_millis(14) {
            let dt = last.elapsed();
            last = Instant::now();
            let input = player_input(client, &held);
            client.frame(dt, input);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn holding_the_key_puts_the_car_back_on_its_wheels() {
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let cache = std::env::temp_dir().join(format!("se_retournee_{}", std::process::id()));
    let mut config = ServerConfig::load(assets.join("server3d.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    let mut game = GameServer::new(&config).unwrap();
    let address = game.net.local_addr().unwrap().to_string();
    let args = [
        "--connect",
        &address,
        "--name",
        "Alice",
        "--assets",
        &assets.to_string_lossy(),
        "--resource-cache",
        &cache.to_string_lossy(),
        "--latency-ms",
        "50",
        "--jitter-ms",
        "5",
    ];
    let options = NetOptions::parse(args.map(str::to_owned)).unwrap();
    let mut alice = NetSession::new(options).unwrap();
    let wish = Wish {
        text: Some("une berline de 1 500 kg à traction".to_owned()),
        ..Wish::default()
    };
    let place = Place {
        name: "Berline".to_owned(),
        at: Vec2::new(0.3, 400.0),
        ..Place::default()
    };
    let world = &mut game.engine.world;
    let (command, id) = edit::create_command(world, wish.design().unwrap().0, &place).unwrap();
    command.apply_forward(world, &game.engine.registry).unwrap();
    let car = entity_by_id(world, id).unwrap();
    run(&mut game, &mut alice, 2.5, &[]);
    let world = &mut game.engine.world;
    let avatar: Entity = world
        .query::<(Entity, &Player)>()
        .iter(world)
        .next()
        .unwrap()
        .0;
    enter_vehicle(world, avatar, car, Some(0)).unwrap();
    run(&mut game, &mut alice, 1.0, &[]);

    // Un tonneau l'a laissée sur le toit.
    let mut state = game.engine.world.get_mut::<VehicleState>(car).unwrap();
    state.roll = PI;
    state.position.y += 1.0;
    run(&mut game, &mut alice, 2.0, &[]);
    let over = |game: &GameServer| {
        let params = &game.engine.world.get::<Vehicle>(car).unwrap().params;
        let state = *game.engine.world.get::<VehicleState>(car).unwrap();
        (is_overturned(params, &state), state)
    };
    let (flipped, before) = over(&game);
    assert!(flipped, "sur le toit : {before:?}");
    run(&mut game, &mut alice, 0.3, &[KeyCode::KeyR]);
    run(&mut game, &mut alice, 0.5, &[]);
    assert!(over(&game).0, "un appui bref ne suffit pas");

    run(&mut game, &mut alice, 2.0, &[KeyCode::KeyR]);
    let (flipped, after) = over(&game);
    assert!(!flipped, "toujours retournée : {after:?}");
    let moved = before.position.with_y(0.0) - after.position.with_y(0.0);
    assert!(moved.length() < 0.5, "déplacée de {moved}");
    let shown = alice.vehicles.predicted_state().unwrap();
    println!(
        "serveur {:?}, conducteur {:?}",
        after.position, shown.position
    );
    assert!(shown.position.distance(after.position) < 0.2);
    assert!((shown.roll - after.roll).abs() < 0.1);

    // Elle repart.
    run(&mut game, &mut alice, 3.0, &[KeyCode::KeyW]);
    let state = game.engine.world.get::<VehicleState>(car).unwrap();
    assert!(state.velocity.length() > 3.0, "{state:?}");
    let _ = std::fs::remove_dir_all(&cache);
}
