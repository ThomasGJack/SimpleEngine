//! Banc du relief creusé : une ruelle pavée entre deux murs, tout l'écran en pierres creusées,
//! relief coupé, sans ombre, puis complet, à tour de rôle dans la même séance.
//!
//! `cargo run --release -p se_render --example creux -- [--size 1920x1080] [--frames N]
//! [--rounds N] [--warm N] [--png dossier]`

use std::path::PathBuf;

use anyhow::{Context, Result};
use glam::{Mat4, Vec2, Vec3};
use se_render::{
    Camera3d, DirectionalLight, Frame3d, ImageData, ModelData, ModelInstance, OffscreenRenderer,
    PostSettings, Quality, SurfaceImages, SurfacePlacement,
};

/// Côté des images.
const SIZE: u32 = 1024;
/// Côté réel de l'image et creux, en mètres.
const METERS: f32 = 2.0;
const DEPTH: f32 = 0.04;

/// Pierres décalées d'un rang sur deux, 8 sur 8 ; 0 au fond des joints, 1 en haut.
fn height(at: Vec2) -> f32 {
    let mut p = at * 8.0;
    p.x += (p.y.floor() * 0.5).fract();
    let edge = (Vec2::splat(0.5) - (p - p.floor() - Vec2::splat(0.5)).abs()).min_element();
    let t = ((edge - 0.05) / 0.12).clamp(0.0, 1.0);
    let rough = (at.x * 151.0).sin() * (at.y * 113.0).cos() * 0.05;
    (t * t * (3.0 - 2.0 * t) * 0.95 + rough).clamp(0.0, 1.0)
}

fn image(pixel: impl Fn(Vec2) -> [f32; 4]) -> Result<ImageData> {
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let at = (Vec2::new(x as f32, y as f32) + 0.5) / SIZE as f32;
            rgba.extend(pixel(at).map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8));
        }
    }
    Ok(ImageData::from_rgba(SIZE, SIZE, rgba)?)
}

fn stones() -> Result<SurfaceImages> {
    Ok(SurfaceImages {
        color: image(|at| {
            let h = height(at);
            [0.3 + 0.4 * h, 0.28 + 0.36 * h, 0.26 + 0.3 * h, 1.0]
        })?,
        normal: Some(image(|at| {
            let e = 0.5 / SIZE as f32;
            let slope =
                |v: Vec2| (height(at + v * e) - height(at - v * e)) * DEPTH / METERS / (2.0 * e);
            let n = Vec3::new(-slope(Vec2::X), slope(Vec2::Y), 1.0).normalize() * 0.5 + 0.5;
            [n.x, n.y, n.z, 1.0]
        })?),
        surface: Some(image(|at| [1.0, 0.85, 0.0, height(at)])?),
        emission: None,
        emission_strength: 0.0,
        normal_strength: 1.0,
        transparent: false,
        relief: DEPTH / METERS,
    })
}

fn median(mut list: Vec<f64>) -> f64 {
    list.sort_unstable_by(f64::total_cmp);
    list.get(list.len() / 2).copied().unwrap_or(0.0)
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let value = |name: &str| {
        let at = args.iter().position(|a| a == name)?;
        args.get(at + 1).cloned()
    };
    let size = value("--size").unwrap_or_else(|| "1920x1080".to_owned());
    let (w, h) = size.split_once('x').context("--size LARGEURxHAUTEUR")?;
    let frames: u32 = value("--frames").map_or(Ok(60), |v| v.parse())?;
    let rounds: u32 = value("--rounds").map_or(Ok(3), |v| v.parse())?;
    let warm: u32 = value("--warm").map_or(Ok(30), |v| v.parse())?;
    let folder = value("--png").map(PathBuf::from);
    let mut renderer = OffscreenRenderer::new(w.parse()?, h.parse()?)?;
    println!("{} ; {size}", renderer.gpu().adapter_summary());

    let look = stones()?;
    let mut slab = |scale: Vec3| -> Result<ModelInstance> {
        let mut model = ModelData::cube(1.0, [1.0; 4]);
        let placement = SurfacePlacement::Meters {
            meters: METERS,
            scale,
        };
        model
            .dress(&look, placement, "")
            .map_err(anyhow::Error::msg)?;
        let id = renderer.load_model(&model)?;
        Ok(ModelInstance::new(id, Mat4::from_scale(scale)))
    };
    let mut instances = vec![
        slab(Vec3::new(6.0, 0.2, 60.0))?,
        slab(Vec3::new(0.3, 9.0, 60.0))?,
        slab(Vec3::new(0.3, 9.0, 60.0))?,
    ];
    for (instance, at) in instances.iter_mut().zip([
        Vec3::new(0.0, -0.1, 0.0),
        Vec3::new(-3.0, 4.5, 0.0),
        Vec3::new(3.0, 4.5, 0.0),
    ]) {
        instance.transform = Mat4::from_translation(at) * instance.transform;
    }
    let views = [
        (
            "ruelle",
            Camera3d::look_at(Vec3::new(0.6, 1.7, 20.0), Vec3::new(-0.4, 1.2, 10.0)),
        ),
        (
            "ras du sol",
            Camera3d::look_at(Vec3::new(0.5, 0.5, 20.0), Vec3::new(0.0, 0.0, 18.0)),
        ),
    ];
    for quality in [Quality::Medium, Quality::High, Quality::Ultra] {
        for (name, camera) in &views {
            let mut times = [const { Vec::new() }; 3];
            for round in 0..rounds {
                for (mode, list) in times.iter_mut().enumerate() {
                    let mut post = PostSettings::preset(quality);
                    post.relief.enabled = mode > 0;
                    post.relief.shadows = mode > 1;
                    let mut frame = Frame3d {
                        light: DirectionalLight {
                            direction: Vec3::new(-0.35, -0.8, -0.45).normalize(),
                            intensity: 3.0,
                            ..DirectionalLight::default()
                        },
                        post,
                        ..Frame3d::new(*camera, &instances)
                    };
                    for i in 0..frames + warm {
                        frame.continuous = i > 0;
                        renderer.draw_3d(&frame)?;
                        renderer.gpu().wait_idle()?;
                        // Les premières images remplissent les caches et la lumière indirecte.
                        if i >= warm {
                            let (gpu, r3d) = renderer.gpu_and_renderer_3d()?;
                            list.push(f64::from(r3d.collect_profile(gpu).gpu_ms));
                        }
                        if let Some(folder) =
                            folder.as_ref().filter(|_| round == 0 && i + 1 == warm)
                        {
                            std::fs::create_dir_all(folder)?;
                            let file = format!("{}_{name}_{mode}.png", quality.name());
                            let shot = renderer.render_3d(&frame)?;
                            std::fs::write(folder.join(file), shot.to_png()?)?;
                        }
                    }
                }
            }
            let [off, bare, full] = times.map(median);
            println!(
                "{:<8} {name:<11} coupé {off:6.2} ms | relief {bare:6.2} ({:+.2}) | avec ombres {full:6.2} ({:+.2})",
                quality.name(),
                bare - off,
                full - off
            );
        }
    }
    Ok(())
}
