//! Phase 185 : la finesse d'un liquide versé suit ce qu'on en voit, et un liquide posé ne coûte rien.
#![allow(clippy::unwrap_used)]

use bevy_ecs::entity::Entity;
use glam::Vec3;
use se_core::Engine;
use se_detail::Eye;

use se_ecs::{EntityId, Transform3d};
use se_liquid::{LiquidDetail, LiquidDrops, LiquidEye, install_liquids};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d, ShapePart3d,
    add_physics3d_systems, register_physics3d_components,
};

fn engine(cells: usize) -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    register_physics3d_components(&mut engine.registry).unwrap();
    install_liquids(&mut engine);
    add_physics3d_systems(&mut engine, Physics3dConfig::default());
    engine
        .world
        .insert_resource(LiquidDetail::Full { cells, live: false });
    engine
}

fn at(place: Vec3) -> Transform3d {
    Transform3d {
        translation: place,
        ..Transform3d::default()
    }
}

/// Un bac carré de 8 cm, et `volume` m³ de liquide lâchés juste au-dessus du fond.
fn poured(engine: &mut Engine, id: u64, liquid: &str, place: Vec3, volume: f64) -> Entity {
    let side = |x: f32, z: f32| ShapePart3d {
        shape: ColliderShape3d::Box {
            half_extents: if x == 0.0 {
                Vec3::new(0.06, 0.02, 0.01)
            } else {
                Vec3::new(0.01, 0.02, 0.06)
            },
        },
        offset: Vec3::new(x, 0.02, z),
        rotation: Vec3::ZERO,
    };
    let bottom = ShapePart3d {
        shape: ColliderShape3d::Box {
            half_extents: Vec3::new(0.06, 0.01, 0.06),
        },
        offset: Vec3::new(0.0, -0.01, 0.0),
        rotation: Vec3::ZERO,
    };
    let parts = [
        bottom,
        side(0.05, 0.0),
        side(-0.05, 0.0),
        side(0.0, 0.05),
        side(0.0, -0.05),
    ];
    let tray = Collider3d::new(ColliderShape3d::Compound {
        parts: parts.into_iter().collect(),
    });
    let fixed = RigidBody3d::new(BodyKind::Fixed);
    engine.world.spawn((at(place), tray, fixed));
    let mut drops = LiquidDrops::new(liquid);
    let above = place + Vec3::Y * 0.025;
    drops.spill(above, volume, Vec3::ZERO);
    engine.world.spawn((at(above), drops, EntityId(id))).id()
}

fn look_from(engine: &mut Engine, place: Vec3) {
    let eye = Eye::new(place.as_dvec3(), -place, 1.0, 1920.0, 1080.0);
    engine.world.insert_resource(LiquidEye(Some(eye)));
}

fn cell(engine: &Engine, entity: Entity) -> f32 {
    let drops = engine.world.get::<LiquidDrops>(entity).unwrap();
    drops.cell().unwrap()
}

fn volume(engine: &Engine, entity: Entity) -> f64 {
    engine.world.get::<LiquidDrops>(entity).unwrap().volume()
}

/// De loin les cellules grossissent, de près elles redeviennent fines, sans perdre une goutte.
#[test]
fn a_liquid_is_as_fine_as_it_looks() {
    let mut engine = engine(40_000);
    let puddle = poured(&mut engine, 1, "honey", Vec3::ZERO, 3e-5);
    look_from(&mut engine, Vec3::new(0.0, 0.2, 0.3));
    for _ in 0..5 {
        engine.tick();
    }
    let (near, before) = (cell(&engine, puddle), volume(&engine, puddle));
    look_from(&mut engine, Vec3::new(0.0, 8.0, 12.0));
    for _ in 0..5 {
        engine.tick();
    }
    let far = cell(&engine, puddle);
    println!("cellules de {near} m de près, {far} m de loin");
    assert!(far > 1.9 * near, "{near} puis {far}");
    look_from(&mut engine, Vec3::new(0.0, 0.2, 0.3));
    for _ in 0..12 {
        engine.tick();
    }
    let again = cell(&engine, puddle);
    assert!((again / near - 1.0).abs() < 0.01, "{near} puis {again}");
    let after = volume(&engine, puddle);
    assert!((after / before - 1.0).abs() < 1e-3, "{before} puis {after}");
}

/// Trop de liquides pour la machine : ceux du fond grossissent, celui sous les yeux reste fin.
#[test]
fn a_full_scene_eases_what_shows_least() {
    let mut engine = engine(12_000);
    look_from(&mut engine, Vec3::new(0.0, 0.2, 0.3));
    let pours: Vec<Entity> = (0..4)
        .map(|n| {
            let place = Vec3::new(0.0, 0.0, n as f32 * -0.6);
            poured(&mut engine, 1 + n, "honey", place, 3e-5)
        })
        .collect();
    for _ in 0..8 {
        engine.tick();
    }
    let cells: Vec<f32> = pours.iter().map(|p| cell(&engine, *p)).collect();
    println!("cellules, du plus proche au plus lointain : {cells:?}");
    assert!(cells.is_sorted());
    assert!(cells[3] > 1.2 * cells[0]);
}

/// Vingt liquides posés : moins de 0,3 ms par image, soit 0,9 ms par tick à 60 images et 20 ticks.
#[test]
fn twenty_settled_liquids_cost_nothing() {
    let run = |count: u32| {
        let mut engine = engine(6_000);
        let pours: Vec<Entity> = (0..count)
            .map(|n| {
                let place = Vec3::new((n % 5) as f32 * 0.3, 0.0, (n / 5) as f32 * 0.3);
                poured(&mut engine, 1 + u64::from(n), "water", place, 2e-6)
            })
            .collect();
        for n in 0..200 {
            engine.tick();
            if pours.iter().all(|p| {
                let drops = engine.world.get::<LiquidDrops>(*p).unwrap();
                drops.is_asleep()
            }) {
                println!("tick : tous posés après {n} ticks");
                break;
            }
        }
        for p in &pours {
            let drops = engine.world.get::<LiquidDrops>(*p).unwrap();
            assert!(drops.is_asleep(), "un liquide posé bouge encore");
        }
        let mut times: Vec<f64> = (0..60)
            .map(|_| {
                let clock = std::time::Instant::now();
                engine.tick();
                clock.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        times.sort_by(f64::total_cmp);
        times[30]
    };
    let (empty, full) = (run(0), run(20));
    println!("tick : {empty:.3} ms à vide, {full:.3} ms avec vingt liquides posés");
    if !cfg!(debug_assertions) {
        assert!(full - empty < 0.9, "{empty} puis {full}");
    }
}
