//! Critère de la phase 158 : poussée d'un panneau, caisses en tempête, abri d'un mur, même
//! rafale partout, coût du vent dans une ville de 1 km.

#![allow(clippy::unwrap_used)]

use bevy_ecs::entity::Entity;
use glam::Vec3;
use se_core::Engine;
use se_ecs::{Environment, Transform3d, WindSource, WindSourceKind};
use se_physics::{BodyKind, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d};
use se_wind::{WindField, WindReport, beaufort_speed};

fn engine(env: Option<Environment>) -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    se_liquid::install_liquids(&mut engine);
    se_wind::install_wind(&mut engine);
    se_physics::add_physics3d_systems(&mut engine, Physics3dConfig::default());
    if let Some(env) = env {
        engine.world.spawn(env);
    }
    engine
}

fn wind(x: f32, gusts: f32) -> Environment {
    Environment {
        wind: [x, 0.0],
        gusts,
        ..Environment::default()
    }
}

fn at(x: f32, y: f32, z: f32) -> Transform3d {
    Transform3d {
        translation: Vec3::new(x, y, z),
        ..Transform3d::default()
    }
}

fn boxed(size: [f32; 3], density: f32) -> Collider3d {
    Collider3d {
        density,
        ..Collider3d::new(ColliderShape3d::Box {
            half_extents: Vec3::from(size) / 2.0,
        })
    }
}

fn block(engine: &mut Engine, center: [f32; 3], size: [f32; 3]) {
    engine
        .world
        .spawn((at(center[0], center[1], center[2]), boxed(size, 1.0)));
}

fn body(engine: &mut Engine, center: [f32; 3], size: [f32; 3], density: f32) -> Entity {
    engine
        .world
        .spawn((
            at(center[0], center[1], center[2]),
            boxed(size, density),
            RigidBody3d::new(BodyKind::Dynamic),
        ))
        .id()
}

fn place(engine: &Engine, e: Entity) -> Vec3 {
    engine.world.get::<Transform3d>(e).unwrap().translation
}

#[test]
fn a_panel_is_pushed_by_the_physics_with_290_newtons() {
    let mut engine = engine(Some(wind(20.0, 0.0)));
    // Panneau de 1 m² lourd et sans poids, à 10 m du sol : son accélération donne la force.
    let panel = body(&mut engine, [0.0, 10.0, 0.0], [0.02, 1.0, 1.0], 50_000.0);
    engine
        .world
        .get_mut::<RigidBody3d>(panel)
        .unwrap()
        .gravity_scale = 0.0;
    engine.run_ticks(21);
    let velocity = engine.world.get::<RigidBody3d>(panel).unwrap().velocity;
    let newtons = velocity.x * 1000.0 / (21.0 * 0.05);
    println!("{newtons:.1} N");
    assert!((newtons / 290.0 - 1.0).abs() < 0.05, "{newtons} N");
}

#[test]
fn in_a_storm_a_light_crate_flies_and_a_heavy_one_stays() {
    let mut engine = engine(Some(wind(beaufort_speed(11.0), 1.0)));
    block(&mut engine, [0.0, -0.5, 0.0], [400.0, 1.0, 400.0]);
    // Carton vide de 1 m de côté (6 m² à 0,75 kg/m²) et caisse de chêne pleine de 700 kg :
    // même taille, même frottement.
    let light = body(&mut engine, [-150.0, 0.5, -5.0], [1.0; 3], 4.5);
    let heavy = body(&mut engine, [-150.0, 0.5, 5.0], [1.0; 3], 700.0);
    let mut top = 0.0f32;
    for _ in 0..200 {
        engine.tick();
        top = top.max(place(&engine, light).y);
    }
    println!(
        "carton : {} (centre monté à {top} m) ; chêne : {}",
        place(&engine, light),
        place(&engine, heavy)
    );
    assert!(place(&engine, light).x > -100.0, "le carton est emporté");
    assert!(top > 0.6, "le carton quitte le sol : {top}");
    assert!(place(&engine, heavy).distance(Vec3::new(-150.0, 0.5, 5.0)) < 0.01);
}

#[test]
fn a_breeze_lets_things_sleep() {
    let mut engine = engine(Some(wind(4.0, 1.0)));
    block(&mut engine, [0.0, -0.5, 0.0], [60.0, 1.0, 60.0]);
    for i in 0..20 {
        body(
            &mut engine,
            [i as f32 * 2.0 - 20.0, 0.5, 0.0],
            [1.0; 3],
            300.0,
        );
    }
    engine.run_ticks(60);
    let physics = engine.world.resource::<se_physics::Physics3d>();
    assert_eq!(physics.active_body_count(), 0);
    assert_eq!(engine.world.resource::<WindReport>().held, 20);
}

#[test]
fn behind_a_wall_the_wind_drops_by_half_and_returns_without_it() {
    let mut engine = engine(Some(wind(15.0, 1.0)));
    block(&mut engine, [0.0, -0.5, 0.0], [60.0, 1.0, 60.0]);
    let wall = engine
        .world
        .spawn((at(0.0, 1.5, 0.0), boxed([0.2, 3.0, 16.0], 1.0)))
        .id();
    let measure = |engine: &mut Engine| {
        let mut sums = [0.0f32; 2];
        for _ in 0..40 {
            engine.tick();
            let field = engine.world.resource::<WindField>();
            sums[0] += field.at(Vec3::new(4.0, 1.0, 0.0)).length();
            sums[1] += field.at(Vec3::new(4.0, 1.0, 25.0)).length();
        }
        sums.map(|s| s / 40.0)
    };
    engine.run_ticks(2);
    let [behind, open] = measure(&mut engine);
    println!("derrière le mur {behind:.2} m/s, à découvert {open:.2} m/s");
    assert!(behind < 0.5 * open, "{behind} contre {open}");
    engine.world.despawn(wall);
    engine.run_ticks(80);
    let [after, open] = measure(&mut engine);
    assert!(after > 0.7 * open, "{after} contre {open}");
}

#[test]
fn a_fan_works_without_wind_and_a_wall_stops_it() {
    let mut engine = engine(None);
    block(&mut engine, [0.0, -0.5, 0.0], [40.0, 1.0, 40.0]);
    block(&mut engine, [0.0, 1.5, 6.0], [8.0, 3.0, 0.2]);
    engine
        .world
        .spawn((at(0.0, 1.0, 0.0), WindSource::new(WindSourceKind::Fan)));
    let ball = engine
        .world
        .spawn((
            at(0.0, 0.2, 2.0),
            Collider3d {
                density: 2.0,
                ..Collider3d::new(ColliderShape3d::Sphere { radius: 0.2 })
            },
            RigidBody3d::new(BodyKind::Dynamic),
        ))
        .id();
    engine.run_ticks(3);
    let field = engine.world.resource::<WindField>().clone();
    assert!(field.at(Vec3::new(0.0, 1.0, 5.0)).z > 5.0);
    assert!(field.at(Vec3::new(0.0, 1.0, 7.5)).length() < 0.1);
    engine.run_ticks(60);
    assert!(place(&engine, ball).z > 3.0, "{}", place(&engine, ball));
}

#[test]
fn two_worlds_compute_the_same_gust() {
    let build = || {
        let mut engine = engine(Some(wind(12.0, 1.0)));
        block(&mut engine, [0.0, 4.0, 0.0], [8.0; 3]);
        engine
    };
    let (mut a, mut b) = (build(), build());
    a.run_ticks(100);
    b.run_ticks(100);
    for i in 0..200 {
        let p = Vec3::new(i as f32 - 100.0, (i % 13) as f32, (i % 37) as f32 - 18.0);
        let wind = |e: &Engine| e.world.resource::<WindField>().at(p);
        assert_eq!(wind(&a), wind(&b));
    }
}

/// Ville de 1 km : 1 600 immeubles, 3 000 objets posés ou en vol.
/// `cargo test -p se_wind --release --test criterion -- --ignored --nocapture`
#[test]
#[ignore = "mesure de performance, en mode release"]
fn a_city_costs_less_than_half_a_millisecond() {
    let mut engine = engine(Some(wind(14.0, 1.0)));
    block(&mut engine, [0.0, -0.5, 0.0], [1000.0, 1.0, 1000.0]);
    for i in 0..40 {
        for j in 0..40 {
            let height = 9.0 + ((i * 7 + j * 13) % 9) as f32 * 4.0;
            let (x, z) = (i as f32 * 25.0 - 487.0, j as f32 * 25.0 - 487.0);
            block(&mut engine, [x, height / 2.0, z], [14.0, height, 14.0]);
        }
    }
    for n in 0..3000 {
        let (x, z) = (
            (n % 60) as f32 * 16.0 - 470.0,
            (n / 60) as f32 * 19.0 - 470.0,
        );
        let density = if n % 10 == 0 { 3.0 } else { 300.0 };
        body(&mut engine, [x, 0.3, z], [0.6; 3], density);
    }
    engine.run_ticks(100);
    let (mut sum, mut worst) = (0.0, 0.0f32);
    for _ in 0..100 {
        engine.tick();
        let ms = engine.world.resource::<WindReport>().step_ms;
        sum += ms;
        worst = worst.max(ms);
    }
    let report = *engine.world.resource::<WindReport>();
    let size = engine.world.resource::<WindField>().map_size();
    println!(
        "{:.3} ms par tick (pire {worst:.3}) ; {report:?} ; carte {size:?}",
        sum / 100.0
    );
    assert!(sum / 100.0 < 0.5);
}
