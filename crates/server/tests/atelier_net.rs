//! Phase 166 en réseau : le plan d'un véhicule fait de pièces donne exactement le même
//! véhicule, le même modèle 3D et le même mouvement au serveur et chez celui qui conduit,
//! avec 100 ms de latence, pour les familles qui roulent et qui volent.

#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use glam::Vec2;
use se_command::entity_by_id;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, Model3d};
use se_net::{ClientOptions, LagSettings, MoveInput, NetClient, Player, ServerConfig};
use se_vehicle::controls::{BUTTON_SPRINT, drive_input};
use se_vehicle::workshop::{Place, Wish, edit, model_glb};
use se_vehicle::{
    SimpleGround, Vehicle, VehicleClient, enter_vehicle, register_vehicle_components,
};
use server::GameServer;

/// Joueur, phrase, commandes pendant l'essai.
const DRIVERS: [(&str, &str, MoveInput); 6] = [
    (
        "Alice",
        "une berline de 1 500 kg à traction",
        drive(1, 1, 0),
    ),
    ("Bob", "une moto de 200 kg", drive(1, 0, 0)),
    (
        "Chloé",
        "un hélicoptère de 2 tonnes",
        drive(1, 0, BUTTON_SPRINT),
    ),
    ("David", "un vaisseau spatial", drive(1, -1, BUTTON_SPRINT)),
    // Phase 169 : en vol dès le départ.
    ("Emma", "un avion de ligne", drive(1, 1, BUTTON_SPRINT)),
    ("Farid", "un planeur de 15 m", drive(0, -1, 0)),
];

const fn drive(throttle: i8, steer: i8, buttons: u8) -> MoveInput {
    MoveInput {
        horn: false,
        x: steer,
        y: throttle,
        buttons,
        turn: 0,
    }
}

#[test]
fn the_same_plan_moves_the_same_way_on_both_sides() {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("server3d.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    let mut game = GameServer::new(&config).unwrap();
    let udp = game.net.local_addr().unwrap();
    let mut players: Vec<NetClient> = DRIVERS
        .iter()
        .map(|(name, _, _)| {
            let mut options = ClientOptions::new(udp, *name);
            options.lag = LagSettings {
                latency: Duration::from_millis(50),
                jitter: Duration::from_millis(5),
                loss: 0.0,
            };
            NetClient::connect(options).unwrap()
        })
        .collect();
    let mut registry = ComponentRegistry::with_base_components();
    register_vehicle_components(&mut registry).unwrap();
    let mut mirrors: Vec<World> = DRIVERS.iter().map(|_| World::new()).collect();
    let mut wheels: Vec<VehicleClient> = DRIVERS.iter().map(|_| VehicleClient::new()).collect();
    let ground = SimpleGround::flat();

    let mut cars: Vec<Entity> = Vec::new();
    let mut started = Instant::now();
    let mut last = Instant::now();
    let mut top = [0.0f32; DRIVERS.len()];
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        game.poll();
        let now = Instant::now();
        let dt = now - last;
        last = now;
        let world = &mut game.engine.world;
        if cars.is_empty() {
            let here: Vec<(Entity, String)> = world
                .query::<(Entity, &Player)>()
                .iter(world)
                .map(|(e, p)| (e, p.name.clone()))
                .collect();
            if here.len() == DRIVERS.len() {
                for (i, (name, text, _)) in DRIVERS.iter().enumerate() {
                    let wish = Wish {
                        text: Some((*text).to_owned()),
                        ..Wish::default()
                    };
                    // Hors du sol posé dans la scène (1 cm plus haut), absent du client d'essai.
                    let place = Place {
                        name: (*name).to_owned(),
                        at: Vec2::new(i as f32 * 40.0 - 60.0, 400.0),
                        altitude: (i > 3).then_some(400.0),
                        ..Place::default()
                    };
                    let (command, id) =
                        edit::create_command(world, wish.design().unwrap().0, &place).unwrap();
                    command.apply_forward(world, &game.engine.registry).unwrap();
                    let car = entity_by_id(world, id).unwrap();
                    let player = here.iter().find(|(_, n)| n == name).unwrap().0;
                    enter_vehicle(world, player, car, Some(0)).unwrap();
                    cars.push(car);
                }
                started = now;
            }
        }
        let since = (now - started).as_secs_f32();
        for (i, (_, _, input)) in DRIVERS.iter().enumerate() {
            let input = if !cars.is_empty() && since > 1.0 {
                *input
            } else {
                drive_input(0, 0, 0)
            };
            players[i].update(dt, input);
            wheels[i].update(&players[i], &ground, dt.as_secs_f32());
            players[i].sync_world(&mut mirrors[i], &registry);
            wheels[i].sync_world(&players[i], &mut mirrors[i], dt.as_secs_f32());
            if let Some(s) = wheels[i].predicted_state() {
                top[i] = top[i].max(s.velocity.length());
            }
        }
        if !cars.is_empty() && since > 9.0 {
            break;
        }
        assert!(now < deadline, "test trop long");
        std::thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    }
    for (i, (_, text, _)) in DRIVERS.iter().enumerate() {
        let own = wheels[i].vehicle().unwrap();
        let there = players[i].mirror_entity(own).unwrap();
        let truth = game.engine.world.get::<Vehicle>(cars[i]).unwrap();
        let seen = mirrors[i].get::<Vehicle>(there).unwrap();
        // Tout ce qui est calculé depuis les pièces est identique, au bit près.
        assert_eq!(truth, seen, "{text}");
        let model = &mirrors[i].get::<Model3d>(there).unwrap().model;
        assert!(model_glb(model).is_some_and(|m| m.len() > 1000), "{model}");
        let s = wheels[i].stats();
        println!(
            "{text} : {:.0} km/h, {} états relus, {} corrections, écart max {:.4} m",
            top[i] * 3.6,
            s.reconciliations,
            s.corrections,
            s.max_correction
        );
        assert!(top[i] > 5.0, "{text} : {} m/s", top[i]);
        assert!(s.reconciliations > 50, "{text} : {s:?}");
        assert!(
            s.corrections * 10 <= s.reconciliations && s.max_correction < 0.5,
            "{text} : {s:?}"
        );
    }
}

#[test]
fn a_hundred_built_vehicles_fit_in_a_tick() {
    let mut engine = se_core::Engine::new(20.0).unwrap();
    se_vehicle::install(&mut engine).unwrap();
    let names = ["berline", "moto", "helicoptere", "vaisseau"];
    for i in 0..100u64 {
        let wish = Wish {
            example: Some(names[(i % 4) as usize].to_owned()),
            ..Wish::default()
        };
        let place = Place {
            name: format!("véhicule {i}"),
            at: Vec2::new((i % 10) as f32 * 30.0, (i / 10) as f32 * 30.0),
            ..Place::default()
        };
        let (command, id) =
            edit::create_command(&mut engine.world, wish.design().unwrap().0, &place).unwrap();
        command
            .apply_forward(&mut engine.world, &engine.registry)
            .unwrap();
        let car = entity_by_id(&mut engine.world, id).unwrap();
        engine
            .world
            .entity_mut(car)
            .insert(se_vehicle::VehicleControls {
                horn: false,
                steer: 1,
                throttle: 1,
                buttons: BUTTON_SPRINT,
            });
    }
    let mut times: Vec<f32> = (0..200)
        .map(|_| {
            let start = Instant::now();
            se_vehicle::vehicle_step_system(&mut engine.world);
            start.elapsed().as_secs_f32() * 1000.0
        })
        .collect();
    times.sort_unstable_by(f32::total_cmp);
    println!("100 véhicules en pièces : {:.2} ms par tick", times[100]);
    assert!(times[100] < 50.0, "{} ms", times[100]);
}
