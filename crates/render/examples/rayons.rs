//! Phase 104 — banc d'essai du ray tracing matériel.
//!
//! Rend une petite ville de cubes (sol miroir, murs, centaines d'objets) hors écran et
//! mesure le temps d'une image dans chaque mode : rendu classique, préréglage haut (RT
//! hybride à mi-résolution), ultra (pleine résolution), et path tracing temps réel.
//!
//! ```text
//! cargo run --release -p se_render --example rayons -- [--size 1920x1080] [--objects 400]
//!     [--frames 60] [--capture dossier]
//! ```
//!
//! Sur un GPU sans ray tracing (ou `SE_RAYTRACING=off`), les modes RT se replient et le banc
//! le dit (temps proches du rendu classique, état « repli »).

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result};
use glam::{Mat4, Vec3};
use se_render::{
    Camera3d, DirectionalLight, Frame3d, MaterialOverride, ModelData, ModelInstance,
    OffscreenRenderer, PostSettings, Quality,
};

struct Args {
    size: (u32, u32),
    objects: u32,
    frames: u32,
    capture: Option<PathBuf>,
}

fn args() -> Result<Args> {
    let mut out = Args {
        size: (1920, 1080),
        objects: 400,
        frames: 60,
        capture: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        let mut value = || {
            it.next()
                .with_context(|| format!("valeur manquante après {a}"))
        };
        match a.as_str() {
            "--size" => {
                let v = value()?;
                let (w, h) = v
                    .split_once('x')
                    .with_context(|| format!("--size attend LxH, reçu {v}"))?;
                out.size = (w.parse()?, h.parse()?);
            }
            "--objects" => out.objects = value()?.parse()?,
            "--frames" => out.frames = value()?.parse()?,
            "--capture" => out.capture = Some(PathBuf::from(value()?)),
            other => anyhow::bail!(
                "option inconnue « {other} » ; options : --size, --objects, --frames, --capture"
            ),
        }
    }
    Ok(out)
}

fn main() -> Result<()> {
    let args = args()?;
    let mut renderer = OffscreenRenderer::new(args.size.0, args.size.1)?;
    let support = renderer.gpu().ray_tracing();
    println!("GPU : {}", renderer.gpu().adapter_summary());
    println!(
        "ray tracing : {} ({}) ; lecture des sommets : {}",
        support.ray_query, support.reason, support.vertex_return
    );
    let plane = renderer.load_model(&ModelData::plane(200.0, [0.5, 0.5, 0.5, 1.0]))?;
    let cube = renderer.load_model(&ModelData::cube(1.0, [1.0, 1.0, 1.0, 1.0]))?;
    let mut instances = vec![ModelInstance {
        material: Some(MaterialOverride {
            base_color: [0.35, 0.37, 0.4, 1.0],
            metallic: 0.8,
            roughness: 0.15,
            ..MaterialOverride::default()
        }),
        ..ModelInstance::new(plane, Mat4::IDENTITY)
    }];
    let side = (args.objects as f32).sqrt().ceil() as u32;
    for i in 0..args.objects {
        let (x, z) = ((i % side) as f32, (i / side) as f32);
        let h = 1.0 + ((i * 7919) % 13) as f32 * 0.6;
        let hue = (i * 37 % 100) as f32 / 100.0;
        instances.push(ModelInstance {
            material: Some(MaterialOverride {
                base_color: [0.3 + 0.6 * hue, 0.4, 0.9 - 0.6 * hue, 1.0],
                roughness: 0.2 + 0.6 * ((i % 5) as f32 / 4.0),
                ..MaterialOverride::default()
            }),
            ..ModelInstance::new(
                cube,
                Mat4::from_translation(Vec3::new(
                    (x - side as f32 * 0.5) * 4.0,
                    h * 0.5,
                    -(z * 4.0) - 4.0,
                )) * Mat4::from_scale(Vec3::new(2.0, h, 2.0)),
            )
        });
    }
    let camera = Camera3d::look_at(Vec3::new(6.0, 5.0, 12.0), Vec3::new(0.0, 1.5, -12.0));
    let light = DirectionalLight {
        direction: Vec3::new(-0.4, -0.8, -0.45).normalize(),
        ..DirectionalLight::default()
    };
    let modes: Vec<(&str, &str, PostSettings)> = {
        let mut off = PostSettings::preset(Quality::High);
        off.ray_tracing.enabled = false;
        let high = PostSettings::preset(Quality::High);
        let ultra = PostSettings::preset(Quality::Ultra);
        let mut path = PostSettings::preset(Quality::High);
        path.ray_tracing.path_tracing = true;
        vec![
            ("haut sans RT", "classique", off),
            ("haut + RT (mi-résolution)", "haut_rt", high),
            ("ultra + RT (pleine résolution)", "ultra_rt", ultra),
            ("path tracing temps réel", "path_tracing", path),
        ]
    };
    println!(
        "{} objets, {}×{}, {} images par mode",
        args.objects, args.size.0, args.size.1, args.frames
    );
    for (name, slug, post) in modes {
        let frame = Frame3d {
            light,
            post,
            continuous: true,
            ..Frame3d::new(camera, &instances)
        };
        for _ in 0..5 {
            renderer.draw_3d(&frame)?;
        }
        renderer.gpu().wait_idle()?;
        let start = Instant::now();
        for _ in 0..args.frames {
            renderer.draw_3d(&frame)?;
        }
        renderer.gpu().wait_idle()?;
        let ms = start.elapsed().as_secs_f64() * 1000.0 / f64::from(args.frames.max(1));
        let stats = renderer.renderer_3d()?.ray_tracing_stats().clone();
        let traced: Vec<&str> = [
            (stats.shadows, "ombres"),
            (stats.reflections, "reflets"),
            (stats.ao, "AO"),
            (stats.path_tracing, "path"),
        ]
        .into_iter()
        .filter(|(on, _)| *on)
        .map(|(_, n)| n)
        .collect();
        println!(
            "{name:<32} {ms:7.2} ms  {:6.1} FPS  tracé : [{}]  {}",
            1000.0 / ms,
            traced.join(", "),
            if stats.fallbacks.is_empty() {
                stats.status.clone()
            } else {
                format!("{} ; {}", stats.status, stats.fallbacks.join(" ; "))
            }
        );
        if let Some(dir) = &args.capture {
            std::fs::create_dir_all(dir)?;
            let image = renderer.render_3d(&frame)?;
            let file = dir.join(format!("rayons_{slug}.png"));
            std::fs::write(&file, image.to_png()?)?;
            println!("  capture : {}", file.display());
        }
    }
    Ok(())
}
