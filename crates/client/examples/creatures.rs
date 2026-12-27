//! Créatures de la phase 177 en images : cinq corps nés d'une phrase avancent sur des bosses.
//!
//! `cargo run --release -p client --example creatures -- <dossier> [secondes] [phrase…]`
//! écrit une image PNG par tick (20 par seconde). Sans phrase : deux, trois, quatre, six et huit
//! pattes. Les cerveaux rangés dans `SE_CREATURES` (exemple `creature` de `se_creature`) servent
//! s'ils existent.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use glam::{EulerRot, Quat, Vec3};
use se_core::Engine;
use se_creature::{CreatureBody, CreatureLife, CreatureWalk, describe, skin};
use se_ecs::{Model3d, Name, Transform3d};
use se_mcp::ScreenshotRequest;
use se_physics::{Collider3d, Physics3dConfig, install_physics3d};
use se_render::TextureFilter;

const FIVE: [&str; 5] = [
    "un chien à trois pattes roux",
    "une autruche",
    "une araignée à huit pattes noire",
    "un cheval brun",
    "un insecte à six pattes vert, lourd devant",
];

fn block(engine: &mut Engine, at: Vec3, turn: Quat, size: Vec3, tint: [f32; 4]) {
    let mut place = Transform3d::from_xyz(at.x, at.y, at.z);
    let (y, x, z) = turn.to_euler(EulerRot::YXZ);
    place.rotation = Vec3::new(x, y, z) * (180.0 / std::f32::consts::PI);
    place.scale = size;
    let mut model = Model3d::new("@cube");
    model.tint = tint;
    let shape = serde_json::json!({ "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } });
    let solid: Collider3d = serde_json::from_value(shape).unwrap();
    engine.world.spawn((place, model, solid));
}

fn main() {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().unwrap_or_else(|| "target/images".to_owned()));
    let seconds: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(10);
    let given: Vec<String> = args.collect();
    let texts: Vec<&str> = if given.is_empty() {
        FIVE.to_vec()
    } else {
        given.iter().map(String::as_str).collect()
    };
    std::fs::create_dir_all(&out).unwrap();
    let root = std::env::var_os("SE_CREATURES")
        .map_or_else(|| PathBuf::from("target/creatures"), PathBuf::from);
    std::fs::create_dir_all(root.join("models")).unwrap();

    let mut engine = Engine::new(20.0).unwrap();
    install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
    se_anim::install_anim(&mut engine, &root, true).unwrap();
    se_creature::install_creatures(&mut engine, &root).unwrap();

    block(
        &mut engine,
        Vec3::new(0.0, -0.5, -20.0),
        Quat::IDENTITY,
        Vec3::new(60.0, 1.0, 80.0),
        [0.30, 0.33, 0.24, 1.0],
    );
    // Des planches et des pierres plates à enjamber.
    for i in 0..90u32 {
        let spin = |k: u32| ((i * k) % 97) as f32 / 97.0;
        let at = Vec3::new(18.0 * spin(37) - 9.0, 0.0, 1.0 - 26.0 * spin(53));
        let size = Vec3::new(0.6 + spin(29), 0.06 + 0.08 * spin(71), 0.3 + 0.5 * spin(43));
        block(
            &mut engine,
            at,
            Quat::from_rotation_y(6.3 * spin(61)),
            size,
            [0.45, 0.43, 0.38, 1.0],
        );
    }
    let mut all = Vec::new();
    let mut slowest = f32::MAX;
    for (i, text) in texts.iter().enumerate() {
        let plan = describe(text).unwrap().plan;
        let model = format!("models/{i}.glb");
        std::fs::write(root.join(&model), skin::glb(&plan)).unwrap();
        let known = |what: &str| {
            let file = format!("{}.{what}.sebrain", plan.name);
            root.join(&file).exists().then_some(file)
        };
        let x = 2.6 * (i as f32 - 0.5 * (texts.len() - 1) as f32);
        slowest = slowest.min(plan.cruise_speed());
        let walk = CreatureWalk {
            goal: Some(Vec3::new(x, 0.0, -60.0)),
            ..CreatureWalk::default()
        };
        let id = engine
            .world
            .spawn((
                Name(plan.name.clone()),
                Transform3d::from_xyz(x, plan.stand_height() + 0.15, 2.0),
                Model3d::new(&model),
                walk,
                CreatureBody {
                    walk: known("marche"),
                    rise: known("releve"),
                    plan,
                },
            ))
            .id();
        all.push(id);
    }
    // Toutes du même pas : celui de la plus lente.
    for id in &all {
        engine.world.get_mut::<CreatureWalk>(*id).unwrap().speed = slowest;
    }

    let mut capturer = Capturer::new(root, TextureFilter::Linear);
    let wide = 3.2 + 1.3 * texts.len() as f32;
    for frame in 0..seconds * 20 {
        engine.tick();
        let z = 2.0 - slowest * frame as f32 / 20.0;
        let request = ScreenshotRequest {
            width: 1280,
            height: 720,
            center: None,
            view_height: None,
            eye: Some([0.55 * wide, 0.32 * wide, z - wide]),
            look_at: Some([0.0, 0.5, z]),
        };
        let png = capturer.capture(&mut engine, &request).unwrap();
        std::fs::write(out.join(format!("f{frame:04}.png")), png).unwrap();
    }
    for id in all {
        println!(
            "{} : {:?}",
            engine.world.get::<Name>(id).unwrap().0,
            engine.world.get::<CreatureLife>(id)
        );
    }
}
