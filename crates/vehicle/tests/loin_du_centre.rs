//! Phase 113 : à 100 km du centre du monde, un véhicule roule, tourne, monte et se heurte
//! comme au centre.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use bevy_ecs::prelude::*;
use glam::{DVec3, Vec3};
use se_command::EntityId;
use se_core::Engine;
use se_ecs::{Name, Transform3d};
use se_physics::{Collider3d, ColliderShape3d, CollisionLayer};
use se_vehicle::{
    GroundResource, SimpleGround, Vehicle, VehicleControls, VehicleKind, VehicleParams,
    VehicleState, VehicleType,
};

const FAR: DVec3 = DVec3::new(100_000.0, 0.0, -100_000.0);

struct Run {
    engine: Engine,
    origin: DVec3,
    cars: Vec<Entity>,
}

/// Rampe (ou route plate), mur, et une voiture arrêtée à percuter, `aside` mètres à côté.
fn run(origin: DVec3, params: &VehicleParams, aside: f32, ramp: bool) -> Run {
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
    if ramp {
        solid(
            "rampe",
            Vec3::new(0.0, 0.0, -45.0),
            8.0,
            Vec3::new(8.0, 0.2, 10.0),
        );
    }
    solid(
        "mur",
        Vec3::new(0.0, 2.0, -140.0),
        0.0,
        Vec3::new(60.0, 4.0, 1.0),
    );
    let mut cars = Vec::new();
    for (id, at) in [
        (1, Vec3::new(0.1, 0.6, 0.3)),
        (2, Vec3::new(0.7 + aside, 0.6, -75.3)),
    ] {
        let mut state = VehicleState::at(Vec3::ZERO, 0.0);
        state.set_exact(origin + at.as_dvec3());
        let vehicle = Vehicle {
            type_name: String::new(),
            cabin: Default::default(),
            params: params.clone(),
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
    // Tout droit dans une voiture arrêtée ; un virage en S ; puis une rampe.
    for (kind, aside, ramp) in [
        ("berline", 0.0, false),
        ("berline", 40.0, false),
        ("berline", 40.0, true),
        ("car", 40.0, true),
        ("moto", 40.0, true),
        ("horse", 40.0, true),
        ("atelier:berline", 40.0, true),
        ("atelier:moto", 40.0, true),
        ("atelier:camionnette", 40.0, true),
        // Phase 167 : une vraie moto, une remorque et un engin de chantier.
        ("atelier:moto-sport", 40.0, false),
        ("atelier:voiture-caravane", 40.0, false),
        ("atelier:chargeuse", 40.0, false),
    ] {
        let params = match kind {
            "car" => VehicleParams::default_for(VehicleKind::Car),
            "moto" => VehicleParams::default_for(VehicleKind::Moto),
            "horse" => VehicleParams::default_for(VehicleKind::Horse),
            built if built.starts_with("atelier:") => {
                let design = se_vehicle::workshop::example(&built["atelier:".len()..]).unwrap();
                VehicleParams::Built(Arc::new(design.assemble().unwrap()))
            }
            real => VehicleType::preset(real).unwrap().params,
        };
        let (mut near, mut far) = (
            run(DVec3::ZERO, &params, aside, ramp),
            run(FAR, &params, aside, ramp),
        );
        let (mut worst, mut shocked) = ([0.0f64; 2], false);
        let parked = near.states()[1].0;
        let mut start = near.states()[0].0;
        let mut after = 0;
        for tick in 0..240 {
            // Une seconde après un choc entre voitures suffit : il amplifie le dernier chiffre
            // d'un arrondi, au centre du monde aussi.
            after += u32::from(shocked);
            if after > 20 {
                break;
            }
            // La rampe se quitte d'un sous-pas à l'autre : au centre aussi, 0,03 mm de décalage au
            // départ y devient plus d'un mètre. Les véhicules sont comparés jusque-là.
            if start.z < if ramp { -42.0 } else { -120.0 } {
                break;
            }
            let steer = match tick {
                _ if aside == 0.0 => 0,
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
            // Les positions seules : une roue qui quitte la rampe un sous-pas plus tôt change la
            // vitesse d'un instant.
            let (here, there) = (near.states(), far.states());
            shocked |= (here[1].0 - parked).with_y(0.0).length() > 0.01;
            for ((a, _), (b, _)) in here.into_iter().zip(there) {
                let gap = &mut worst[usize::from(shocked)];
                *gap = gap.max((a - b).length());
            }
            start = start.min(near.states()[0].0);
        }
        assert!(start.z < -30.0, "{kind} n'a pas avancé : {start}");
        println!(
            "{kind} : écart maximal {:.3} mm, {:.3} mm après le choc, avant {:.1} m",
            worst[0] * 1000.0,
            worst[1] * 1000.0,
            -start.z
        );
        // Une caravane oscille : au centre aussi, un départ décalé de 0,01 mm finit à 0,5 mm.
        let most = if kind == "atelier:voiture-caravane" {
            0.005
        } else {
            0.001
        };
        assert!(worst[0] < most, "{kind} : {} m d'écart", worst[0]);
        assert!(worst[1] < 0.02, "{kind} : {} m d'écart", worst[1]);
    }
}
