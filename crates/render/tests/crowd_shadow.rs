//! Phase 65 : dans un monde vaste (ville et forêt d'un kilomètre), un personnage de foule
//! projette une ombre complète au sol, dans tous les préréglages.
//!
//! `SE_SHOT_DIR=dossier` enregistre les images.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use glam::{Mat4, Vec3};
use se_render::{
    Camera3d, CrowdAgent, CrowdConfig, Frame3d, ModelData, ModelInstance, OffscreenRenderer,
    PostSettings, Quality, Sky,
};

const SIZE: (u32, u32) = (480, 270);

fn save(name: &str, image: &se_render::ImageData) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(PathBuf::from(dir).join(name), image.to_png().unwrap()).unwrap();
    }
}

#[test]
fn a_walker_casts_a_full_shadow_in_a_wide_world() {
    let Ok(mut renderer) = OffscreenRenderer::new(SIZE.0, SIZE.1) else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    let glb =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/models/personnage_lod0.glb");
    let lods = [ModelData::from_glb_file(glb).unwrap()];
    let ground = renderer
        .load_model(&ModelData::plane(1200.0, [0.5, 0.5, 0.5, 1.0]))
        .unwrap();
    let (gpu, three) = renderer.gpu_and_3d().unwrap();
    let model = three.load_crowd_model(gpu, "personnage", &lods).unwrap();
    let instances = [ModelInstance::new(ground, Mat4::IDENTITY)];
    let camera = Camera3d {
        far: 700.0,
        ..Camera3d::look_at(Vec3::new(0.0, 2.9, 5.5), Vec3::new(0.0, 1.0, -2.0))
    };
    let agents = [CrowdAgent::new(model, 1, Mat4::IDENTITY)];
    let sky = Sky {
        sun_direction: Vec3::new(-0.75, -0.6, 0.2).normalize(),
        ..Sky::default()
    };
    let mut areas = Vec::new();
    for quality in [Quality::Low, Quality::Medium, Quality::High] {
        let settings = PostSettings::preset(quality);

        let mut images = Vec::new();
        for shadows in [false, true] {
            let (_, three) = renderer.gpu_and_3d().unwrap();
            three.crowd_mut().unwrap().set_config(CrowdConfig {
                shadows,
                ..CrowdConfig::default()
            });
            let mut frame = Frame3d {
                crowd: &agents,
                post: settings.clone(),
                ..Frame3d::new(camera, &instances)
            };
            frame.light = sky.light();
            frame.sky = Some(sky);
            let image = renderer.render_3d(&frame).unwrap();
            save(&format!("ombre_{quality:?}_{shadows}.png"), &image);
            images.push(image);
        }
        let darker = images[0]
            .rgba()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(images[1].rgba().as_chunks::<4>().0)
            .filter(|(a, b)| a[1] > b[1].saturating_add(25))
            .count();
        println!("{quality:?} : {darker} pixels assombris");
        areas.push(darker);
    }
    let min = areas.iter().min().copied().unwrap();
    assert!(min > 500, "ombre du personnage : {areas:?} pixels");
}
