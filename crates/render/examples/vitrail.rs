//! Phase 75 (Vitrail) : mesure du temps par image avec 1000 objets transparents qui se
//! croisent (verre, eau, fumée, feuillage), hors écran.
//!
//! `cargo run --release -p se_render --example vitrail -- [--weighted] [--low|--high]
//! [--size 1920x1080] [--fsr 0.67] [--opaque] [--no-lueur] [--no-shadows] [--capture] [--png image.png]`
//!
//! Par défaut, images continues comme en jeu ; `--capture` : images isolées, comme une
//! capture d'écran (Lueur et les ombres recalculées en entier à chaque image).
//! `--opaque` : mêmes objets opaques (comparaison du coût de la transparence).

use std::time::Instant;

use anyhow::{Context, Result};
use glam::{Mat4, Quat, Vec3};
use se_render::{
    Camera3d, Frame3d, MaterialOverride, ModelData, ModelInstance, OffscreenRenderer, PostSettings,
    Quality, ShadingModel, TransparencyMode, Upscaling,
};

fn lcg(state: &mut u64) -> f32 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    ((*state >> 33) as f32) / (1u64 << 31) as f32
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let (w, h) = value("--size")
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        })
        .unwrap_or((1920u32, 1080u32));
    let quality = if has("--low") {
        Quality::Low
    } else if has("--high") {
        Quality::High
    } else {
        Quality::Medium
    };
    let mut post = PostSettings::preset(quality);
    if has("--no-lueur") {
        post.lueur.enabled = false;
    }
    if has("--no-shadows") {
        post.shadows.enabled = false;
    }
    if has("--weighted") {
        post.transparency.mode = TransparencyMode::Weighted;
    }
    let opaque = has("--opaque");
    let mut renderer = OffscreenRenderer::new(w, h).context("GPU indisponible")?;
    let cube = renderer.load_model(&ModelData::cube(1.0, [1.0; 4]))?;
    let ground = renderer.load_model(&ModelData::plane(60.0, [0.35, 0.36, 0.38, 1.0]))?;
    let mut instances = vec![ModelInstance::new(ground, Mat4::IDENTITY)];
    let mut seed = 75u64;
    for _ in 0..1000 {
        let pos = Vec3::new(
            (lcg(&mut seed) - 0.5) * 8.0,
            0.3 + lcg(&mut seed) * 4.0,
            (lcg(&mut seed) - 0.5) * 6.0,
        );
        let rot = Quat::from_euler(
            glam::EulerRot::XYZ,
            lcg(&mut seed) * 6.3,
            lcg(&mut seed) * 6.3,
            lcg(&mut seed) * 6.3,
        );
        let scale = Vec3::new(
            0.15 + lcg(&mut seed) * 0.6,
            0.15 + lcg(&mut seed) * 0.6,
            0.02 + lcg(&mut seed) * 0.2,
        );
        let color = [lcg(&mut seed), lcg(&mut seed), lcg(&mut seed)];
        let mut i =
            ModelInstance::new(cube, Mat4::from_scale_rotation_translation(scale, rot, pos));
        let glass = lcg(&mut seed) > 0.5 && !opaque;
        let alpha = if opaque {
            1.0
        } else {
            0.15 + lcg(&mut seed) * 0.6
        };
        i.material = Some(MaterialOverride {
            shading: if glass {
                ShadingModel::Glass
            } else {
                ShadingModel::Standard
            },
            base_color: [color[0], color[1], color[2], alpha],
            ..MaterialOverride::default()
        });
        instances.push(i);
    }
    let camera = Camera3d::look_at(Vec3::new(0.0, 2.0, 7.0), Vec3::new(0.0, 1.8, 0.0));
    let upscaling = value("--fsr")
        .and_then(|s| s.parse::<f32>().ok())
        .map_or(Upscaling::default(), Upscaling::fsr);
    let continuous = !has("--capture");
    let mut frame = Frame3d {
        post,
        upscaling,
        dt: 1.0 / 60.0,
        ..Frame3d::new(camera, &instances)
    };
    // Chauffe : pipelines créés, Lueur convergée en continu.
    for i in 0..if continuous { 60 } else { 3 } {
        frame.continuous = continuous && i > 0;
        renderer.draw_3d(&frame)?;
        renderer.gpu().wait_idle()?;
    }
    let n = if continuous { 240 } else { 30 };
    let begin = Instant::now();
    for _ in 0..n {
        renderer.draw_3d(&frame)?;
        renderer.gpu().wait_idle()?;
    }
    let ms = begin.elapsed().as_secs_f64() * 1000.0 / f64::from(n);
    println!(
        "{} — {w}x{h}, préréglage {quality:?}, {upscaling:?}, {}, 1000 {}, {:?} : {ms:.2} ms par image ({:.0} FPS)",
        renderer.gpu().adapter_summary(),
        if continuous { "continu" } else { "capture" },
        if opaque { "opaques" } else { "transparents" },
        frame.post.transparency.mode,
        1000.0 / ms
    );
    let lueur = renderer.renderer_3d()?.lueur_stats().to_json();
    println!("Lueur : {lueur}");
    if let Some(path) = value("--png") {
        frame.continuous = false;
        std::fs::write(&path, renderer.render_3d(&frame)?.to_png()?)?;
        println!("image : {path}");
    }
    Ok(())
}
