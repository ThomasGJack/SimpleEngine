//! Phase 32 : cape simulée (NeDO en WGSL) sur un personnage qui marche ; le tissu suit les
//! épaules, tombe, et ne traverse pas les capsules du corps. `SE_SHOT_DIR=d` écrit
//! `phase32_tissu_cape.png` (4 instants, de trois quarts arrière). Sans GPU : ignoré, sauf
//! avec `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::cloth_view::ClothSystem;
use client::view3d::{SceneModels, collect_3d};
use glam::Vec3;
use se_character::{Catalog, Character, Cloth};
use se_core::Engine;
use se_ecs::{Animator, Transform3d};
use se_render::{Camera3d, ImageData, ModelData, OffscreenRenderer};

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

#[test]
fn cape_follows_walking_character_without_crossing_the_body() {
    let renderer = OffscreenRenderer::new(360, 480);
    let mut renderer = match renderer {
        Ok(r) => r,
        Err(e) => {
            assert!(
                std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"),
                "GPU requis : {e}"
            );
            eprintln!("pas de GPU, test ignoré : {e}");
            return;
        }
    };
    let catalog = Catalog::load(&assets()).unwrap();
    let character = Character::random(&catalog, 11)
        .patched(
            &serde_json::json!({"parts": {"cape": "cape_longue", "chapeau": null},
                                "colors": {"cape": "#8e1b2c"}}),
            &catalog,
        )
        .unwrap();
    let mut engine = Engine::new(30.0).unwrap();
    se_character::install_character(&mut engine).unwrap();
    let entity = engine
        .world
        .spawn((
            se_command::EntityId(1),
            Transform3d::IDENTITY,
            character,
            Animator::new("marche"),
            Cloth::new("cape"),
        ))
        .id();
    let mut models = SceneModels::new(assets());
    let mut system = ClothSystem::new(assets());
    let mut shots: Vec<ImageData> = Vec::new();
    let mut worst = f32::MAX;
    let mut nedo = None;
    for frame in 0..60 {
        engine.run_ticks(1);
        let mut load = |path: &std::path::Path| {
            ModelData::from_glb_file(path).and_then(|m| renderer.load_model(&m))
        };
        let mut scene = collect_3d(
            &mut engine.world,
            &engine.registry,
            0.0,
            &mut models,
            &mut load,
        )
        .unwrap();
        scene
            .apply_animations(renderer.renderer_3d().unwrap())
            .unwrap();
        let (gpu, three) = renderer.gpu_and_3d().unwrap();
        system.simulate(
            gpu,
            three,
            &scene.characters,
            &mut scene.instances,
            &scene.joint_palette,
            (scene.origin, 1.0 / 30.0, None),
        );
        assert!(system.last_error.is_none(), "{:?}", system.last_error);
        let (positions, gap) = system.inspect(gpu, entity).unwrap().unwrap();
        assert!(
            positions.iter().all(|p| p.is_finite()),
            "tissu divergent à l'image {frame}"
        );
        nedo = system.uses_nedo(entity);
        if frame >= 10 {
            worst = worst.min(gap);
        }
        if frame % 15 == 14 {
            let eye = Vec3::new(1.6, 1.6, -2.6);
            let camera = Camera3d {
                fov_y: 38f32.to_radians(),
                ..Camera3d::look_at(eye, Vec3::new(0.0, 1.0, 0.0))
            };
            let frame3d = se_render::Frame3d {
                light: scene.light,
                joint_palette: &scene.joint_palette,
                morph_weights: &scene.morph_weights,
                ..se_render::Frame3d::new(camera, &scene.instances)
            };
            shots.push(renderer.render_3d(&frame3d).unwrap());
        }
    }
    eprintln!("NeDO : {nedo:?} ; distance min tissu / corps : {worst:.4} m");
    assert_eq!(
        nedo,
        Some(true),
        "les poids NeDO livrés doivent être utilisés"
    );
    assert!(worst > -0.01, "le tissu traverse le corps ({worst} m)");
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        let (w, h) = (shots[0].width(), shots[0].height());
        let mut strip = vec![0u8; (w * h * 4) as usize * shots.len()];
        let n = shots.len() as u32;
        for (k, shot) in shots.iter().enumerate() {
            for y in 0..h {
                let src = (y * w * 4) as usize;
                let dst = ((y * w * n + k as u32 * w) * 4) as usize;
                strip[dst..dst + (w * 4) as usize]
                    .copy_from_slice(&shot.rgba()[src..src + (w * 4) as usize]);
            }
        }
        std::fs::create_dir_all(&dir).unwrap();
        let image = ImageData::from_rgba(w * n, h, strip).unwrap();
        std::fs::write(
            PathBuf::from(dir).join("phase32_tissu_cape.png"),
            image.to_png().unwrap(),
        )
        .unwrap();
    }
}
