//! Phases 113 et 161 : l'eau se comporte loin du centre du monde comme au centre.
#![allow(clippy::unwrap_used)]

use bevy_ecs::entity::Entity;
use glam::{DVec3, Vec3};
use se_core::Engine;
use se_ecs::{FlowEdge, FlowPool, LiquidFlow, Transform3d};
use se_liquid::{FlowField, LiquidDrops, install_liquids};
use se_physics::{
    BodyKind, CharacterController, CharacterInput, Collider3d, ColliderShape3d, Physics3dConfig,
    RigidBody3d,
};

/// 100 km, et un endroit à 10 km du centre.
const FAR: f64 = 102_400.0;
const AWAY: f64 = 10_240.0;

fn engine() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    install_liquids(&mut engine);
    se_physics::add_physics3d_systems(&mut engine, Physics3dConfig::default());
    engine
}

fn at(p: DVec3) -> Transform3d {
    let mut t = Transform3d::default();
    t.set_position(p);
    t
}

fn block(engine: &mut Engine, center: DVec3, half: [f32; 3]) {
    let shape = ColliderShape3d::Box {
        half_extents: Vec3::from(half),
    };
    engine.world.spawn((at(center), Collider3d::new(shape)));
}

fn run(engine: &mut Engine, ticks: u32) {
    for _ in 0..ticks {
        engine.tick();
    }
    let faults = engine.take_new_faults();
    assert!(faults.is_empty(), "{faults:?}");
}

fn place(engine: &Engine, entity: Entity, from: DVec3) -> Vec3 {
    let t = engine.world.get::<Transform3d>(entity).unwrap();
    (t.position() - from).as_vec3()
}

/// Un barrage de 1,2 m d'eau cède, le courant emporte un personnage et une caisse flotte.
fn flood(x: f64) -> (Vec3, Vec3, f64, f32) {
    let mut engine = engine();
    let home = DVec3::new(x, 0.0, -x);
    block(&mut engine, home - DVec3::Y * 0.5, [30.0, 0.5, 10.0]);
    let lake = LiquidFlow {
        edges: [FlowEdge::Wall; 4],
        pools: vec![FlowPool {
            level: 2.4,
            min: [(home.x - 20.0) as f32, (home.z - 10.0) as f32],
            max: [home.x as f32, (home.z + 10.0) as f32],
        }],
        ..LiquidFlow::new([40.0, 20.0], 0.5)
    };
    let lake = engine.world.spawn((lake, at(home))).id();
    let man = CharacterController {
        input: CharacterInput::default(),
        ..CharacterController::default()
    };
    let man = engine
        .world
        .spawn((man, at(home + DVec3::new(5.0, 0.0, 0.0))))
        .id();
    let shape = ColliderShape3d::Box {
        half_extents: Vec3::splat(0.4),
    };
    let float = Collider3d {
        density: 400.0,
        ..Collider3d::new(shape)
    };
    let float = engine
        .world
        .spawn((
            float,
            RigidBody3d::new(BodyKind::Dynamic),
            at(home + DVec3::new(9.0, 0.4, 3.0)),
        ))
        .id();
    run(&mut engine, 60);
    let field = engine.world.get::<FlowField>(lake).unwrap();
    let probe = (home + DVec3::new(8.0, 0.0, 0.0)).as_vec3();
    (
        place(&engine, man, home),
        place(&engine, float, home),
        field.grid().volume(),
        field.sample(probe).map_or(0.0, |s| s.surface),
    )
}

#[test]
fn a_flood_is_the_same_100_km_away() {
    let near = flood(0.0);
    let far = flood(FAR);
    println!("au centre {near:?}\nà 100 km {far:?}");
    assert!(
        near.0.x > 6.0,
        "le courant emporte le personnage : {near:?}"
    );
    assert!((near.2 - far.2).abs() < 0.01, "{} {}", near.2, far.2);
    assert!((near.3 - far.3).abs() < 0.02, "{} {}", near.3, far.3);
    // L'eau est lue au centimètre près à 100 km.
    assert!(near.0.distance(far.0) < 0.1, "{} {}", near.0, far.0);
    assert!(near.1.distance(far.1) < 0.2, "{} {}", near.1, far.1);
}

/// Cinq litres versés sur un sol à rebords : même nappe à 10 km.
#[test]
fn drops_settle_10_km_away() {
    let settle = |x: f64| {
        let mut engine = engine();
        let home = DVec3::new(x, 0.0, x);
        block(&mut engine, home - DVec3::Y * 0.1, [0.5, 0.1, 0.5]);
        for (dx, dz) in [(0.25, 0.0), (-0.25, 0.0), (0.0, 0.25), (0.0, -0.25)] {
            let half = if dx == 0.0 {
                [0.3, 0.2, 0.05]
            } else {
                [0.05, 0.2, 0.3]
            };
            block(&mut engine, home + DVec3::new(dx, 0.2, dz), half);
        }
        run(&mut engine, 2);
        let mut drops = LiquidDrops::new("water");
        drops.spill((home + DVec3::Y * 0.12).as_vec3(), 0.005, Vec3::ZERO);
        let water = engine.world.spawn((at(home), drops)).id();
        run(&mut engine, 160);
        let drops = engine.world.get::<LiquidDrops>(water).unwrap();
        let mut y: Vec<f32> = drops.drops.iter().map(|d| d.at.y).collect();
        y.sort_by(f32::total_cmp);
        let out = (drops.drops.iter())
            .filter(|d| (d.at.as_dvec3() - home).as_vec3().abs().max_element() > 0.2)
            .count();
        (drops.volume(), y[y.len() * 95 / 100], y[0], out)
    };
    let (near, far) = (settle(0.0), settle(AWAY));
    println!("au centre {near:?}, à 10 km {far:?}");
    assert_eq!((near.3, far.3), (0, 0), "aucune goutte ne s'échappe");
    assert!((near.0 - far.0).abs() < 1e-8);
    assert!(
        (near.1 - far.1).abs() < 0.01 && far.2 > 0.0,
        "{near:?} {far:?}"
    );
}
