//! Liquides versés : filets continus, miel qui s'étale lentement, boue en tas, surface des cuves.
#![allow(clippy::unwrap_used)]

use bevy_ecs::entity::Entity;
use glam::Vec3;
use se_core::Engine;
use se_ecs::{EntityId, LiquidLayer, LiquidSource, LiquidTank, Transform3d};
use se_liquid::{LiquidDrops, TankRipples, install_liquids};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d, add_physics3d_systems,
    register_physics3d_components,
};

fn engine() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    register_physics3d_components(&mut engine.registry).unwrap();
    install_liquids(&mut engine);
    add_physics3d_systems(&mut engine, Physics3dConfig::default());
    engine
}

fn run(engine: &mut Engine, seconds: f32) {
    for _ in 0..(seconds * 20.0).round() as u32 {
        engine.tick();
    }
}

fn at(x: f32, y: f32, z: f32) -> Transform3d {
    Transform3d {
        translation: Vec3::new(x, y, z),
        ..Transform3d::default()
    }
}

fn floor(engine: &mut Engine) {
    let ground = Collider3d::new(ColliderShape3d::Box {
        half_extents: Vec3::new(4.0, 0.5, 4.0),
    });
    let fixed = RigidBody3d::new(BodyKind::Fixed);
    engine.world.spawn((at(0.0, -0.5, 0.0), ground, fixed));
}

/// Un bec de `rate` m³/s à `height` mètres du sol.
fn spout(engine: &mut Engine, liquid: &str, rate: f32, height: f32) -> Entity {
    let radius = 0.005_f32;
    let speed = rate / (std::f32::consts::PI * radius * radius);
    let source = LiquidSource {
        radius,
        jet: Some([0.0, -speed, 0.0]),
        liquid: Some(liquid.to_owned()),
        ..LiquidSource::new(rate)
    };
    engine.world.spawn((at(0.0, height, 0.0), source)).id()
}

/// Rayon où se trouve presque tout le liquide posé, et sa hauteur au milieu.
fn puddle(drops: &LiquidDrops) -> (f32, f32) {
    let mut away: Vec<f32> = (drops.drops.iter())
        .filter(|d| !d.flying)
        .map(|d| d.at.x.hypot(d.at.z) + d.volume.cbrt() / 2.0)
        .collect();
    away.sort_by(f32::total_cmp);
    let edge = away.get(away.len() * 98 / 100).copied().unwrap_or(0.0);
    let top = (drops.drops.iter())
        .filter(|d| !d.flying)
        .map(|d| d.at.y + d.volume.cbrt() / 2.0)
        .fold(0.0, f32::max);
    (edge, top)
}

/// Une nappe de miel s'élargit comme le dit Huppert (1982) :
/// R = 0,715 (g Q³ / 3ν)^(1/8) √t.
#[test]
fn honey_spreads_as_slowly_as_the_law_says() {
    let mut engine = engine();
    floor(&mut engine);
    let rate = 4.5e-5_f32;
    let tap = spout(&mut engine, "honey", rate, 0.1);
    let viscosity = 14.1 / 1419.8;
    for seconds in [2.0_f32, 4.0] {
        run(&mut engine, 2.0);
        let (edge, top) = puddle(engine.world.get::<LiquidDrops>(tap).unwrap());
        let law = 0.715 * (9.81 * rate.powi(3) / (3.0 * viscosity)).powf(0.125) * seconds.sqrt();
        println!("{seconds} s : rayon {edge:.3} m, loi {law:.3} m, hauteur {top:.4} m");
        assert!((edge / law - 1.0).abs() < 0.2, "{edge} contre {law}");
    }
}

/// Le même jet : l'eau est partie loin, le miel est encore un disque, la boue tient en tas.
#[test]
fn water_runs_honey_creeps_and_mud_heaps() {
    let seen = ["water", "honey", "mud"].map(|liquid| {
        let mut engine = engine();
        floor(&mut engine);
        let tap = spout(&mut engine, liquid, 4.5e-5, 0.1);
        run(&mut engine, 3.0);
        engine.world.get_mut::<LiquidSource>(tap).unwrap().open = false;
        run(&mut engine, 5.0);
        if liquid == "mud" {
            let before = puddle(engine.world.get::<LiquidDrops>(tap).unwrap()).0;
            run(&mut engine, 20.0);
            let after = puddle(engine.world.get::<LiquidDrops>(tap).unwrap()).0;
            // Des gouttes se tassent un peu, et pas pareil sur chaque système (4,6 % sous Windows).
            assert!(
                after < 1.07 * before,
                "la boue rampe : {before} puis {after}"
            );
        }
        let (edge, top) = puddle(engine.world.get::<LiquidDrops>(tap).unwrap());
        println!("{liquid} : rayon {edge:.3} m, hauteur {top:.4} m");
        (edge, top)
    });
    let [water, honey, mud] = seen;
    assert!(water.0 > 1.5 * honey.0);
    assert!(mud.1 > 1.5 * water.1);
    // Un tas de boue s'arrête quand sa pente ne vainc plus son seuil : h = √(2τR/ρg), donc un
    // rayon fixé par son volume, 8π/15 h R².
    let volume = 4.5e-5 * 3.0;
    let slope = (2.0 * 38.0 / (1601.0 * 9.81_f32)).sqrt();
    let law = (volume * 15.0 / (8.0 * std::f32::consts::PI) / slope).powf(0.4);
    println!("tas de boue : loi {law:.3} m");
    assert!((0.85..1.3).contains(&(mud.0 / law)));
}

/// Un jet est un seul filet du bec au sol, plus fin en bas, de son vrai débit.
#[test]
fn a_jet_is_one_unbroken_thread() {
    for liquid in ["water", "honey"] {
        let mut engine = engine();
        floor(&mut engine);
        let tap = spout(&mut engine, liquid, 4.5e-5, 0.15);
        run(&mut engine, 2.0);
        let drops = engine.world.get::<LiquidDrops>(tap).unwrap();
        let threads = drops.threads();
        assert_eq!(threads.len(), 1, "{liquid}");
        let line = &threads[0];
        assert!((line[0].at.y - 0.15).abs() < 1e-3);
        let (first, last) = (line[2], line[line.len() - 2]);
        println!(
            "{liquid} : {:.4} m en haut, {:.4} m en bas",
            first.radius, last.radius
        );
        assert!(last.at.y < 0.05, "{liquid} : {}", last.at.y);
        assert!(last.radius < 0.9 * first.radius);
        let flows: Vec<f32> = line[2..line.len() - 2]
            .iter()
            .map(|p| std::f32::consts::PI * p.radius * p.radius * p.velocity.length() / 4.5e-5)
            .collect();
        let mean = flows.iter().sum::<f32>() / flows.len() as f32;
        println!("{liquid} : débit {mean:.3}, points {flows:.2?}");
        assert!((mean - 1.0).abs() < 0.06, "{liquid} : {mean}");
        // Les points sortent par paquets d'un sous-pas : le filet garde de légères bosses.
        assert!(
            flows.iter().all(|f| (f - 1.0).abs() < 0.35),
            "{liquid} : {flows:?}"
        );
    }
}

fn tank(engine: &mut Engine, liquid: &str) -> Entity {
    let layer = LiquidLayer {
        liquid: liquid.to_owned(),
        volume: 0.007,
    };
    let tank = LiquidTank {
        size: [0.24, 0.34, 0.24],
        layers: vec![layer],
        outlet: None,
        levels: Vec::new(),
        glass: true,
    };
    engine
        .world
        .spawn((at(0.0, 0.0, 0.0), tank, EntityId(900)))
        .id()
}

fn wave(engine: &Engine, tank: Entity) -> f32 {
    engine
        .world
        .get_resource::<TankRipples>()
        .and_then(|r| r.heights(tank, 1.0))
        .map_or(0.0, |h| h.iter().fold(0.0, |m, v| m.max(v.abs())))
}

/// Un cube d'acier lâché dans une cuve y fait des vagues qui se calment ; dans le miel, une
/// simple bosse qui s'étale.
#[test]
fn a_tank_answers_to_what_falls_in_it() {
    let later = ["water", "honey"].map(|liquid| {
        let mut engine = engine();
        floor(&mut engine);
        let tank = tank(&mut engine, liquid);
        run(&mut engine, 0.5);
        assert_eq!(wave(&engine, tank), 0.0, "{liquid} bouge toute seule");
        let mut cube = Collider3d::new(ColliderShape3d::Box {
            half_extents: Vec3::splat(0.03),
        });
        cube.density = 7850.0;
        let body = RigidBody3d::new(BodyKind::Dynamic);
        engine.world.spawn((at(0.03, 0.4, 0.0), cube, body));
        let (mut highest, mut later) = (0.0_f32, 0.0_f32);
        for tick in 0..60 {
            run(&mut engine, 0.05);
            let now = wave(&engine, tank);
            highest = highest.max(now);
            if tick >= 40 {
                later = later.max(now);
            }
        }
        run(&mut engine, 40.0);
        let left = wave(&engine, tank);
        println!(
            "{liquid} : {:.1} mm au plus, {:.3} mm après 43 s",
            highest * 1e3,
            left * 1e3
        );
        assert!(left < 0.1 * highest + 1e-5, "{left}");
        let kept = engine.world.get::<LiquidTank>(tank).unwrap().volume();
        assert!((kept - 0.007).abs() < 3e-4, "{kept}");
        assert!((0.005..0.08).contains(&highest), "{highest}");
        later
    });
    // Deux secondes après, l'eau clapote encore, le miel est plat.
    assert!(later[1] < 0.1 * later[0], "{later:?}");
}
