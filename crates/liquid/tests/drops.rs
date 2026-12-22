//! Phase 161 : petits volumes en gouttes, comparés aux lois connues.
#![allow(clippy::unwrap_used)]

use bevy_ecs::entity::Entity;
use glam::Vec3;
use se_core::Engine;
use se_ecs::{EntityId, FlowEdge, LiquidFlow, LiquidLayer, LiquidSource, LiquidTank, Transform3d};
use se_liquid::{FlowField, LiquidDrops, install_liquids};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d, ShapePart3d,
    add_physics3d_systems, register_physics3d_components,
};

fn engine() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    register_physics3d_components(&mut engine.registry).unwrap();
    install_liquids(&mut engine);
    add_physics3d_systems(&mut engine, Physics3dConfig::default());
    engine
}

fn at(x: f32, y: f32, z: f32) -> Transform3d {
    Transform3d {
        translation: Vec3::new(x, y, z),
        ..Transform3d::default()
    }
}

fn run(engine: &mut Engine, seconds: f32) {
    for _ in 0..(seconds * 20.0).round() as u32 {
        engine.tick();
    }
}

fn wall(center: [f32; 3], half: [f32; 3]) -> ShapePart3d {
    ShapePart3d {
        shape: ColliderShape3d::Box {
            half_extents: half.into(),
        },
        offset: center.into(),
        rotation: Vec3::ZERO,
    }
}

/// Boîte ouverte de côté intérieur `side` et de hauteur `height`, parois de 2 cm. Origine : le
/// milieu du fond intérieur.
fn bucket(side: f32, height: f32) -> Collider3d {
    let (h, w) = (side / 2.0, 0.01);
    Collider3d::new(ColliderShape3d::Compound {
        parts: [
            wall([0.0, -w, 0.0], [h + 2.0 * w, w, h + 2.0 * w]),
            wall([h + w, height / 2.0, 0.0], [w, height / 2.0, h + 2.0 * w]),
            wall([-h - w, height / 2.0, 0.0], [w, height / 2.0, h + 2.0 * w]),
            wall([0.0, height / 2.0, h + w], [h + 2.0 * w, height / 2.0, w]),
            wall([0.0, height / 2.0, -h - w], [h + 2.0 * w, height / 2.0, w]),
        ]
        .into_iter()
        .collect(),
    })
}

fn spill(engine: &mut Engine, liquid: &str, place: Vec3, volume: f64, velocity: Vec3) -> Entity {
    let mut drops = LiquidDrops::new(liquid);
    drops.spill(place, volume, velocity);
    let at = at(place.x, place.y, place.z);
    engine.world.spawn((at, drops)).id()
}

fn drops(engine: &Engine, entity: Entity) -> &LiquidDrops {
    engine.world.get::<LiquidDrops>(entity).unwrap()
}

/// Hauteur sous laquelle se trouvent 99 % des gouttes, et la plus basse.
fn heights(drops: &LiquidDrops) -> (f32, f32) {
    let mut y: Vec<f32> = drops.drops.iter().map(|d| d.at.y).collect();
    y.sort_by(f32::total_cmp);
    (y[y.len() * 99 / 100], y[0])
}

/// Dix litres dans un seau carré de 30 cm montent à la bonne hauteur et y restent, puis dorment.
#[test]
fn ten_liters_fill_a_bucket_to_the_right_height() {
    let mut engine = engine();
    let fixed = RigidBody3d::new(BodyKind::Fixed);
    engine
        .world
        .spawn((at(0.0, 0.0, 0.0), bucket(0.3, 0.4), fixed));
    run(&mut engine, 0.1);
    let water = spill(
        &mut engine,
        "water",
        Vec3::new(0.0, 0.16, 0.0),
        0.01,
        Vec3::ZERO,
    );
    for _ in 0..10 {
        run(&mut engine, 1.0);
        let d = drops(&engine, water);
        let fastest = d
            .drops
            .iter()
            .map(|d| d.velocity.length())
            .fold(0.0, f32::max);
        let mean = d.drops.iter().map(|d| d.at.y).sum::<f32>() / d.drops.len() as f32;
        println!(
            "moyenne {mean:.4} {:?} {} {fastest:.3}",
            heights(d),
            d.drops.len()
        );
    }
    let d = drops(&engine, water);
    let side = d.drops[0].volume.cbrt();
    let top = heights(d).0 + side / 2.0;
    println!(
        "surface à {top:.3} m, {} gouttes de {side:.4} m",
        d.drops.len()
    );
    assert!(heights(d).1 > 0.0, "une goutte a traversé le seau");
    assert!((d.volume() - 0.01).abs() < 1e-7);
    assert!(d.is_asleep());
    assert!((top / 0.1111 - 1.0).abs() < 0.06, "{top}");
}

/// Un jet horizontal tombe selon la parabole, et tout ce qu'il verse finit dans l'étendue.
#[test]
fn a_jet_follows_its_parabola_and_nothing_is_lost() {
    let mut engine = engine();
    let ground = Collider3d::new(ColliderShape3d::Box {
        half_extents: Vec3::new(8.0, 0.5, 8.0),
    });
    let fixed = RigidBody3d::new(BodyKind::Fixed);
    engine.world.spawn((at(0.0, -0.5, 0.0), ground, fixed));
    let flow = LiquidFlow {
        edges: [FlowEdge::Wall; 4],
        ..LiquidFlow::new([12.0, 12.0], 0.1)
    };
    let field = engine.world.spawn((at(0.0, 0.0, 0.0), flow)).id();
    let jet = LiquidSource {
        radius: 0.01,
        jet: Some([3.0, 0.0, 0.0]),
        ..LiquidSource::new(3e-4)
    };
    let tap = engine.world.spawn((at(-2.0, 1.25, 0.0), jet)).id();
    run(&mut engine, 10.0);
    // Chute de h : √(2h/g), à 3 m/s vers l'avant. L'air la raccourcit à peine.
    let d = drops(&engine, tap);
    let low: Vec<f32> = (d.drops.iter())
        .filter(|d| d.at.y < 0.15 && d.velocity.y < -3.0)
        .map(|d| d.at.x + 2.0 - 3.0 * (2.0 * (1.25 - d.at.y) / 9.81).sqrt())
        .collect();
    println!("{} gouttes, écart à la parabole {low:.3?}", d.drops.len());
    assert!(!low.is_empty());
    assert!(low.iter().all(|x| x.abs() < 0.04));
    let water = engine
        .world
        .get::<FlowField>(field)
        .unwrap()
        .grid()
        .volume();
    let total = water + d.volume();
    println!(
        "{:.4} L au sol, {:.4} L en l'air",
        water * 1e3,
        d.volume() * 1e3
    );
    assert!((total - 3e-3).abs() < 3e-6, "{total}");
}

/// Une cuve percée se vide comme le dit Torricelli : la hauteur baisse en parabole du temps.
#[test]
fn a_pierced_tank_empties_like_torricelli() {
    let mut engine = engine();
    let layer = LiquidLayer {
        liquid: "water".to_owned(),
        volume: 0.25,
    };
    let tank = LiquidTank {
        size: [0.5, 1.2, 0.5],
        layers: vec![layer],
        outlet: None,
        levels: Vec::new(),
        glass: true,
    };
    let id = EntityId(900);
    let tank = engine.world.spawn((at(0.0, 1.0, 0.0), tank, id)).id();
    let hole = LiquidSource {
        radius: 0.01,
        jet: Some([1.0, 0.0, 0.0]),
        from: Some(id),
        ..LiquidSource::new(0.0)
    };
    let hole = engine.world.spawn((at(0.27, 1.0, 0.0), hole)).id();
    run(&mut engine, 60.0);
    let level = engine.world.get::<LiquidTank>(tank).unwrap().tops()[0];
    // √h = √h₀ − 0,61 (a/A) √(g/2) t
    let area = std::f32::consts::PI * 1e-4 / 0.25;
    let law = (1.0 - 0.61 * area * (9.81f32 / 2.0).sqrt() * 60.0).powi(2);
    println!("après 60 s : {level:.3} m, loi {law:.3}");
    assert!((level - law).abs() < 0.01);
    let fastest = drops(&engine, hole).drops.last().unwrap().velocity;
    println!("sortie à {fastest:?}");
}

/// Un seau qu'on penche se vide au sol ; le liquide y coule ensuite comme une étendue.
#[test]
fn a_tipped_bucket_empties_on_the_ground() {
    let mut engine = engine();
    let ground = Collider3d::new(ColliderShape3d::Box {
        half_extents: Vec3::new(8.0, 0.5, 8.0),
    });
    let fixed = RigidBody3d::new(BodyKind::Fixed);
    engine.world.spawn((at(0.0, -0.5, 0.0), ground, fixed));
    let flow = LiquidFlow {
        edges: [FlowEdge::Wall; 4],
        ..LiquidFlow::new([12.0, 12.0], 0.1)
    };
    let field = engine.world.spawn((at(0.0, 0.0, 0.0), flow)).id();
    let held = RigidBody3d::new(BodyKind::Kinematic);
    let pail = engine
        .world
        .spawn((at(0.0, 1.0, 0.0), bucket(0.2, 0.3), held))
        .id();
    run(&mut engine, 0.2);
    let water = spill(
        &mut engine,
        "water",
        Vec3::new(0.0, 1.12, 0.0),
        0.005,
        Vec3::ZERO,
    );
    run(&mut engine, 2.0);
    let held = drops(&engine, water).volume();
    println!("{:.3} L dans le seau", held * 1e3);
    assert!((held - 0.005).abs() < 1e-7);
    for i in 1..=40 {
        engine
            .world
            .get_mut::<Transform3d>(pail)
            .unwrap()
            .rotation
            .z = -3.25 * i as f32;
        engine.tick();
    }
    run(&mut engine, 4.0);
    let left = drops(&engine, water).volume();
    let spread = engine
        .world
        .get::<FlowField>(field)
        .unwrap()
        .grid()
        .volume();
    println!(
        "{:.4} L au sol, {:.4} L encore en gouttes",
        spread * 1e3,
        left * 1e3
    );
    assert!(
        (spread + left - 0.005).abs() < 5e-9 + 1e-7,
        "{}",
        spread + left
    );
    assert!(left < 2e-4);
}
