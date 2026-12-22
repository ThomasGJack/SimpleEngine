//! Un conducteur en ligne dont la connexion se tait, ou dont le véhicule suit un trajet imposé.

#![allow(clippy::unwrap_used)]

use bevy_ecs::entity::Entity;
use glam::Vec3;
use se_core::Engine;
use se_ecs::Transform3d;
use se_net::{ControlHook, MoveInput, Player};
use se_vehicle::{
    ScriptedMotion, Vehicle, VehicleControlHook, VehicleKind, VehicleState, enter_vehicle,
    file::VehicleType,
};

const DT: f32 = 0.05;

/// Voiture lancée à 20 m/s, un joueur en ligne au volant.
fn drive() -> (Engine, Entity, Entity) {
    let mut engine = Engine::new(20.0).unwrap();
    se_vehicle::install(&mut engine).unwrap();
    let vehicle: Vehicle = VehicleType::builtin(VehicleKind::Car).component();
    let state = VehicleState {
        velocity: Vec3::new(0.0, 0.0, -20.0),
        speed: 20.0,
        ..VehicleState::at(Vec3::new(0.0, 0.5, 0.0), 0.0)
    };
    let car = engine
        .world
        .spawn((vehicle, state, state.transform(&Transform3d::IDENTITY)))
        .id();
    let player = Player {
        client_id: 1,
        name: "Alice".into(),
    };
    let avatar = engine.world.spawn((player, Transform3d::IDENTITY)).id();
    enter_vehicle(&mut engine.world, avatar, car, Some(0)).unwrap();
    (engine, car, avatar)
}

fn z(engine: &Engine, car: Entity) -> f32 {
    engine.world.get::<VehicleState>(car).unwrap().position.z
}

fn send(engine: &mut Engine, avatar: Entity, times: usize) {
    for _ in 0..times {
        let used =
            VehicleControlHook.apply_input(&mut engine.world, avatar, MoveInput::new(0, 1), DT);
        assert!(used);
    }
}

#[test]
fn a_silent_driver_does_not_freeze_the_car_nor_gain_time() {
    let (mut engine, car, avatar) = drive();
    // Une seconde de commandes : un pas par commande, rien de plus.
    for _ in 0..20 {
        send(&mut engine, avatar, 1);
        let before = z(&engine, car);
        engine.tick();
        assert_eq!(z(&engine, car), before, "le système n'ajoute aucun pas");
    }
    // Un trou d'une demi-seconde est couvert par les commandes en retard.
    let before = z(&engine, car);
    for _ in 0..10 {
        engine.tick();
    }
    assert_eq!(z(&engine, car), before);
    // Au-delà, la voiture roule seule et ralentit, au lieu de rester figée à pleine vitesse.
    let speed = engine.world.get::<VehicleState>(car).unwrap().speed;
    for _ in 0..20 {
        engine.tick();
    }
    let alone = z(&engine, car);
    assert!(alone < before - 10.0, "{before} -> {alone}");
    assert!(engine.world.get::<VehicleState>(car).unwrap().speed < speed);
    // Les 20 pas faits sans le conducteur sont repris sur ses commandes en retard : 40
    // commandes reçues en 20 ticks ne donnent que 20 pas.
    let mut steps = 0;
    for _ in 0..20 {
        for _ in 0..2 {
            let before = z(&engine, car);
            send(&mut engine, avatar, 1);
            steps += u32::from(z(&engine, car) != before);
        }
        engine.tick();
    }
    assert_eq!(steps, 20);
    // Dette réglée : le rattrapage normal de deux commandes par tick reprend.
    let before = z(&engine, car);
    send(&mut engine, avatar, 1);
    let once = z(&engine, car);
    send(&mut engine, avatar, 1);
    assert!(once < before && z(&engine, car) < once);
}

#[test]
fn a_driver_does_not_push_a_vehicle_off_its_path() {
    let (mut engine, car, avatar) = drive();
    engine.world.entity_mut(car).insert(ScriptedMotion);
    let before = *engine.world.get::<VehicleState>(car).unwrap();
    send(&mut engine, avatar, 5);
    for _ in 0..30 {
        engine.tick();
    }
    assert_eq!(*engine.world.get::<VehicleState>(car).unwrap(), before);
    assert!(
        VehicleControlHook
            .control_state(&engine.world, avatar)
            .is_none()
    );
}
