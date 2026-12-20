//! Démo phase 18 : personnages animés (squelette glTF) rendus hors écran.
//!
//! `cargo run -p se_render --example characters -- sortie.png [nombre] [animation]`

use anyhow::{Context, Result};
use glam::{Mat4, Quat, Vec3};
use se_render::{AnimationPose, Camera3d, Frame3d, ModelData, ModelInstance, OffscreenRenderer};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let output = args.first().map_or("personnages.png", String::as_str);
    let count: usize = args
        .get(1)
        .map_or(Ok(25), |s| s.parse())
        .context("nombre")?;
    let clip_name = args.get(2).map_or("marche", String::as_str);

    let character = ModelData::from_glb_file("assets/models/personnage.glb")?;
    println!(
        "personnage : {} os, animations : {}",
        character.skeleton.joint_count(),
        character.skeleton.clip_names().join(", ")
    );
    let mut renderer = OffscreenRenderer::new(1280, 720)?;
    let model = renderer.load_model(&character)?;
    let ground = renderer.load_model(&ModelData::plane(60.0, [0.25, 0.45, 0.2, 1.0]))?;
    let clip = renderer.renderer_3d()?.clip_index(model, clip_name)?;

    let side = (count as f32).sqrt().ceil() as usize;
    let mut instances = vec![ModelInstance::new(ground, Mat4::IDENTITY)];
    for i in 0..count {
        let (x, z) = ((i % side) as f32, (i / side) as f32);
        let position = Vec3::new(
            (x - side as f32 / 2.0) * 1.6,
            0.0,
            (z - side as f32 / 2.0) * 1.6,
        );
        instances.push(ModelInstance {
            pose: Some(AnimationPose {
                clip: Some(clip),
                time: i as f32 * 0.137,
                looping: true,
            }),
            ..ModelInstance::new(
                model,
                Mat4::from_rotation_translation(Quat::from_rotation_y(i as f32 * 0.4), position),
            )
        });
    }
    let half = side as f32 * 0.8 + 1.0;
    let camera = Camera3d::look_at(
        Vec3::new(half * 1.1, half * 0.9, half * 1.6),
        Vec3::new(0.0, 0.6, 0.0),
    );
    let image = renderer.render_3d(&Frame3d::new(camera, &instances))?;
    std::fs::write(output, image.to_png()?)?;
    println!("image écrite : {output}");
    Ok(())
}
