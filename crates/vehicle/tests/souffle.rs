//! Phase 169 : le souffle d'un rotor dans le vent du monde.

#![allow(clippy::unwrap_used)]

use glam::{Vec2, Vec3};
use se_core::Engine;
use se_ecs::Transform3d;
use se_vehicle::VehicleState;
use se_vehicle::machine::{Core, Element};
use se_vehicle::workshop::{Place, edit, example};
use se_wind::WindField;

/// Moteur avec le vent et un aéronef posé à `altitude`.
fn world_with(name: &str, altitude: f32) -> (Engine, se_command::EntityId) {
    let mut engine = Engine::new(20.0).unwrap();
    se_vehicle::install(&mut engine).unwrap();
    se_wind::install_wind(&mut engine);
    let place = Place {
        name: name.to_owned(),
        at: Vec2::ZERO,
        altitude: Some(altitude),
        yaw: 0.0,
    };
    let (command, id) =
        edit::create_command(&mut engine.world, example(name).unwrap(), &place).unwrap();
    command
        .apply_forward(&mut engine.world, &engine.registry)
        .unwrap();
    (engine, id)
}

#[test]
fn a_hovering_helicopter_blows_the_ground_and_not_itself() {
    let (mut engine, id) = world_with("helicoptere", 12.0);
    engine.run_ticks(40);
    let entity = se_command::entity_by_id(&mut engine.world, id).unwrap();
    let state = *engine.world.get::<VehicleState>(entity).unwrap();
    let at = engine.world.get::<Transform3d>(entity).unwrap().translation;
    let (built, _) = edit::built_of(&mut engine.world, id).unwrap();
    let Core::Machine(machine) = &built.core else {
        panic!("un hélicoptère est une machine");
    };
    let disc: f32 = machine
        .elements
        .iter()
        .map(|(_, _, e)| match e {
            Element::Rotor(r) if r.spin != 0.0 => std::f32::consts::PI * r.radius * r.radius,
            _ => 0.0,
        })
        .sum();
    let field = engine.world.get_resource::<WindField>().unwrap();
    // Froude : l'air part deux fois plus vite que sous les pales, `2 √(m g / 2 ρ A)`.
    let expected = 2.0 * (built.masses.mass * 9.81 / (2.0 * 1.2235 * disc)).sqrt();
    let under = field.at(at - Vec3::Y * 1.5);
    assert!(
        (-under.y / expected - 1.0).abs() < 0.1,
        "{under}, {expected} attendus"
    );
    let side = field.at(Vec3::new(at.x + 9.0, 0.4, at.z));
    assert!(side.x > 3.0 && side.y.abs() < 3.0, "{side}");
    let far = field.at(Vec3::new(400.0, 1.0, 0.0));
    assert!(far.length() < 0.01, "{far}");
    // Le vent moyen, que lisent les véhicules prédits, l'ignore.
    assert_eq!(field.mean_at(at - Vec3::Y * 1.5), Vec3::ZERO);
    assert!((state.position.y - 12.0).abs() < 2.0, "{}", state.position);
}
