//! Phase 196 : la mer dans une vraie scène. Seul le vent la change, le fond la courbe, et ce qui
//! flotte, le serveur et les joueurs lisent la même surface.
#![allow(clippy::unwrap_used)]

use glam::{DVec3, Quat, Vec2, Vec3};
use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::{Environment, Sea, SeaState, Transform3d, Water};
use se_liquid::{Basins, WaterClock, install_liquids, sea_now};
use se_physics::{BodyKind, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d};

/// Pente de la plage : 1 pour 20.
const SLOPE: f32 = 0.05;

fn engine(wind: [f32; 2]) -> (Engine, Entity) {
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    install_liquids(&mut engine);
    se_physics::add_physics3d_systems(&mut engine, Physics3dConfig::default());
    engine.world.spawn(Environment {
        wind,
        ..Environment::default()
    });
    let water: Water =
        serde_json::from_value(serde_json::json!({ "size": [4000, 4000], "depth": 60 })).unwrap();
    let sea = engine
        .world
        .spawn((water, Sea::default(), Transform3d::default()))
        .id();
    (engine, sea)
}

/// Plage droite : la mer à −X, l'eau à zéro en X = 0.
fn beach(engine: &mut Engine) {
    let long = 800.0;
    let turn = Quat::from_rotation_z(SLOPE.atan());
    let place = Transform3d {
        translation: turn * Vec3::new(0.0, -5.0, 0.0),
        rotation: Vec3::Z * SLOPE.atan().to_degrees(),
        ..Transform3d::default()
    };
    let shape = ColliderShape3d::Box {
        half_extents: Vec3::new(long, 5.0, 600.0),
    };
    engine.world.spawn((place, Collider3d::new(shape)));
}

fn level(engine: &Engine, x: f64, z: f64) -> f32 {
    let basins = engine.world.resource::<Basins>();
    basins
        .surface_exactly(DVec3::new(x, 900.0, z))
        .unwrap()
        .surface
}

/// Hauteur significative pendant `seconds`, en un point.
fn height(engine: &mut Engine, x: f64, seconds: u32) -> f32 {
    let mut all = Vec::new();
    for _ in 0..seconds * 20 {
        engine.tick();
        all.push(level(engine, x, 0.0));
    }
    let mean = all.iter().sum::<f32>() / all.len() as f32;
    4.0 * (all.iter().map(|h| (h - mean).powi(2)).sum::<f32>() / all.len() as f32).sqrt()
}

#[test]
fn a_new_sea_is_already_the_one_of_its_wind() {
    let (mut engine, sea) = engine([15.0, 0.0]);
    let tall = height(&mut engine, 0.0, 900);
    assert!((tall - 5.0).abs() < 1.0, "{tall}");
    // Rien ne change : rien n'est réécrit, donc rien n'est renvoyé aux joueurs.
    let state = *engine.world.get::<SeaState>(sea).unwrap();
    assert_eq!(state.from, state.to);
}

#[test]
fn only_the_wind_raises_the_sea() {
    let (mut engine, sea) = engine([4.0, 0.0]);
    engine.tick();
    let read = |engine: &Engine| {
        let time = se_liquid::water_seconds(&engine.world);
        sea_now(&engine.world, sea, time).unwrap().height
    };
    let calm = read(&engine);
    let mut query = engine.world.query::<&mut Environment>();
    let mut env = query.single_mut(&mut engine.world).unwrap();
    env.wind = [18.0, 0.0];
    // Une journée de jeu en dix minutes.
    env.day_length = 600.0;
    let mut last = (calm, level(&engine, 3.0, 4.0));
    for i in 0..20 * 600 {
        engine.tick();
        let now = (read(&engine), level(&engine, 3.0, 4.0));
        assert!((now.0 - last.0).abs() < 0.05, "la mer saute au tick {i}");
        assert!((now.1 - last.1).abs() < 0.6, "l'eau saute au tick {i}");
        last = now;
    }
    // 18 m/s pendant 24 h : presque établie (7,3 m).
    assert!(
        calm < 0.6 && (5.5..7.6).contains(&last.0),
        "{calm} {last:?}"
    );
}

#[test]
fn waves_die_on_the_beach_and_reach_the_sand() {
    let (mut engine, _) = engine([12.0, 0.0]);
    beach(&mut engine);
    engine.tick();
    engine.tick();
    let mut wet = 0;
    let (mut far, mut near) = (Vec::new(), Vec::new());
    for _ in 0..20 * 300 {
        engine.tick();
        far.push(level(&engine, -1400.0, 0.0));
        near.push(level(&engine, -15.0, 0.0));
        // Un mètre au-dessus de l'eau calme, le sable est mouillé par les grandes vagues.
        wet += u32::from(level(&engine, 10.0, 0.0) > 10.0 * SLOPE);
    }
    let tall = |h: &[f32]| {
        let mean = h.iter().sum::<f32>() / h.len() as f32;
        4.0 * (h.iter().map(|h| (h - mean).powi(2)).sum::<f32>() / h.len() as f32).sqrt()
    };
    let (far, near) = (tall(&far), tall(&near));
    // Au-dessus de 0,75 m d'eau calme, il ne reste que des vagues brisées.
    assert!(far > 2.0 && near < 0.5 * far && near > 0.2, "{far} {near}");
    assert!(wet > 50 && wet < 5900, "{wet}");
}

/// Une île plate dont tout le dessus est au sec : la houle du large ne la traverse pas.
#[test]
fn no_swell_runs_over_a_flat_island() {
    for top in [0.0, 0.3] {
        let (mut engine, _) = engine([10.0, 0.0]);
        let shape = ColliderShape3d::Box {
            half_extents: Vec3::new(60.0, 5.0, 60.0),
        };
        let place = Transform3d::from_xyz(0.0, top - 5.0, 0.0);
        engine.world.spawn((place, Collider3d::new(shape)));
        engine.tick();
        let open = height(&mut engine, -900.0, 30);
        let inland = height(&mut engine, 0.0, 30);
        assert!(open > 1.0 && inland < 0.1 * open, "{top} : {open} {inland}");
    }
}

#[test]
fn a_float_follows_the_wave_and_a_hull_reads_it_whole() {
    let (mut engine, _) = engine([12.0, 0.0]);
    let ball = Collider3d {
        density: 300.0,
        ..Collider3d::new(ColliderShape3d::Sphere { radius: 0.4 })
    };
    let ball = engine
        .world
        .spawn((
            ball,
            RigidBody3d::new(BodyKind::Dynamic),
            Transform3d::default(),
        ))
        .id();
    let mut off = 0.0f32;
    for i in 0..20 * 120 {
        engine.tick();
        let p = engine.world.get::<Transform3d>(ball).unwrap().translation;
        let water = level(&engine, p.x.into(), p.z.into());
        if i > 100 {
            off = off.max((p.y - water).abs());
        }
    }
    assert!(off < 0.6, "{off}");
    let basins = engine.world.resource::<Basins>();
    let centre = DVec3::new(120.0, 900.0, -40.0);
    let points = [Vec2::ZERO, Vec2::new(3.0, 1.0), Vec2::new(-8.0, 12.0)];
    let mut out = [None; 3];
    basins.levels(centre, &points, &mut out);
    for (p, got) in points.iter().zip(out) {
        let one = level(
            &engine,
            centre.x + f64::from(p.x),
            centre.z + f64::from(p.y),
        );
        assert!((got.unwrap() - one).abs() < 2e-3, "{got:?} {one}");
    }
}

#[test]
fn two_machines_at_the_same_time_see_the_same_wave() {
    let (mut server, sea) = engine([14.0, 5.0]);
    beach(&mut server);
    for _ in 0..400 {
        server.tick();
    }
    // Le joueur ne reçoit que l'état de la mer et l'heure.
    let (mut player, own) = engine([14.0, 5.0]);
    beach(&mut player);
    player.tick();
    player.tick();
    let state = *server.world.get::<SeaState>(sea).unwrap();
    player.world.entity_mut(own).insert(state);
    // L'heure du dernier tick calculé : celle du suivant est déjà affichée.
    let now = se_liquid::water_seconds(&server.world) - 0.05;
    player.world.insert_resource(WaterClock(now));
    player.tick();
    for i in 0..60 {
        let (x, z) = (f64::from(i) * 7.0 - 400.0, f64::from(i) * -3.0);
        let (a, b) = (level(&server, x, z), level(&player, x, z));
        assert!((a - b).abs() < 1e-4, "{x} {z} : {a} {b}");
    }
}
