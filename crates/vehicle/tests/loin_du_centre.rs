//! Phase 113 : à 100 km du centre du monde, un véhicule roule, tourne, monte et se heurte
//! comme au centre.

#![allow(clippy::unwrap_used)]

use bevy_ecs::prelude::*;
use glam::{DVec3, Vec3};
use se_command::EntityId;
use se_core::Engine;
use se_ecs::{Name, Transform3d};
use se_physics::{Collider3d, ColliderShape3d, CollisionLayer};
use se_vehicle::{
    GroundResource, SimpleGround, Vehicle, VehicleControls, VehicleParams, VehicleState,
    VehicleType,
};

const FAR: DVec3 = DVec3::new(100_000.0, 0.0, -100_000.0);

struct Run {
    engine: Engine,
    origin: DVec3,
    cars: Vec<Entity>,
}

/// Plancher de boîtes, rampe, mur, et une voiture arrêtée à percuter.
fn run(origin: DVec3, params: VehicleParams) -> Run {
    let mut engine = Engine::new(20.0).unwrap();
    engine
        .world
        .insert_resource(GroundResource::new(SimpleGround::flat()));
    se_vehicle::install(&mut engine).unwrap();
    let mut solid = |name: &str, at: Vec3, tilt: f32, half: Vec3| {
        engine.world.spawn((
            Name(name.to_owned()),
            Transform3d {
                rotation: Vec3::new(tilt, 0.0, 0.0),
                ..Transform3d::at(origin + at.as_dvec3())
            },
            Collider3d {
                layer: CollisionLayer::Building,
                ..Collider3d::new(ColliderShape3d::Box { half_extents: half })
            },
        ));
    };
    solid(
        "rampe",
        Vec3::new(0.0, 0.0, -45.0),
        8.0,
        Vec3::new(8.0, 0.2, 10.0),
    );
    solid(
        "mur",
        Vec3::new(0.0, 2.0, -140.0),
        0.0,
        Vec3::new(60.0, 4.0, 1.0),
    );
    let mut cars = Vec::new();
    for (id, at) in [
        (1, Vec3::new(0.1, 0.6, 0.2)),
        (2, Vec3::new(0.7, 0.6, -75.3)),
    ] {
        let mut state = VehicleState::at(Vec3::ZERO, 0.0);
        state.set_exact(origin + at.as_dvec3());
        let vehicle = Vehicle {
            type_name: String::new(),
            params,
            seats: 0,
        };
        let pose = state.transform(&Transform3d::IDENTITY);
        cars.push(
            engine
                .world
                .spawn((EntityId(id), vehicle, state, pose))
                .id(),
        );
    }
    engine.world.entity_mut(cars[0]).insert(VehicleControls {
        throttle: 1,
        ..VehicleControls::default()
    });
    Run {
        engine,
        origin,
        cars,
    }
}

impl Run {
    fn states(&self) -> Vec<(DVec3, VehicleState)> {
        self.cars
            .iter()
            .map(|&car| {
                let s = *self.engine.world.get::<VehicleState>(car).unwrap();
                let shown = self.engine.world.get::<Transform3d>(car).unwrap();
                assert_eq!(shown.position(), s.exact());
                (s.exact() - self.origin, s)
            })
            .collect()
    }
}

#[test]
fn un_vehicule_roule_pareil_a_cent_kilometres() {
    for kind in ["berline", "car", "moto", "horse"] {
        let params = VehicleType::preset(kind).unwrap().params;
        let (mut near, mut far) = (run(DVec3::ZERO, params), run(FAR, params));
        let mut worst = 0.0f64;
        let mut start = near.states()[0].0;
        for tick in 0..240 {
            // Un virage en S après la rampe.
            let steer = match tick {
                100..110 => 1,
                110..120 => -1,
                _ => 0,
            };
            for game in [&mut near, &mut far] {
                let car = game.cars[0];
                game.engine
                    .world
                    .get_mut::<VehicleControls>(car)
                    .unwrap()
                    .steer = steer;
                game.engine.tick();
            }
            for ((a, sa), (b, sb)) in near.states().into_iter().zip(far.states()) {
                worst = worst.max((a - b).length());
                assert!(
                    (sa.velocity - sb.velocity).length() < 0.02,
                    "{kind} tick {tick}"
                );
            }
            start = start.min(near.states()[0].0);
        }
        assert!(start.z < -30.0, "{kind} n'a pas avancé : {start}");
        println!(
            "{kind} : écart maximal {:.3} mm, avant {:.1} m",
            worst * 1000.0,
            -start.z
        );
        assert!(worst < 0.01, "{kind} : {worst} m d'écart");
    }
}
