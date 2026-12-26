//! Coût de l'appareil photo (phase 210) : la même scène sans appareil, avec la cellule seule,
//! puis avec flou d'objectif, défauts et flou de mouvement, par tranches alternées.
//!
//! ```text
//! cargo run --release -p se_render --example appareil -- [largeur hauteur] [images] [dossier]
//! ```
//!
//! Avec un dossier, la dernière image de chaque réglage y est enregistrée.

use std::collections::BTreeMap;

use glam::{Mat4, Vec3};
use se_render::{
    Camera3d, Frame3d, LightScale, MaterialOverride, ModelData, ModelId, ModelInstance, Mover,
    OffscreenRenderer, PhysicalCamera, PostSettings, Quality,
};

type Failure = Box<dyn std::error::Error>;

const NAMES: [&str; 5] = [
    "sans appareil",
    "exposition seule",
    "flou d'objectif",
    "flou de mouvement",
    "tout ensemble",
];

/// Un sol et 400 cubes, du premier plan à 80 m ; un sur trois se déplace.
fn scene(cube: ModelId, time: f32) -> (Vec<ModelInstance>, Vec<Mover>) {
    let place = |at: Vec3, size: Vec3, color: [f32; 3]| ModelInstance {
        material: Some(MaterialOverride {
            base_color: [color[0], color[1], color[2], 1.0],
            ..MaterialOverride::default()
        }),
        ..ModelInstance::new(cube, Mat4::from_translation(at) * Mat4::from_scale(size))
    };
    let mut all = vec![place(
        Vec3::new(0.0, -0.1, -40.0),
        Vec3::new(120.0, 0.2, 120.0),
        [0.35, 0.33, 0.3],
    )];
    let mut movers = Vec::new();
    for i in 0..400u32 {
        let (row, column) = ((i / 20) as f32, (i % 20) as f32 - 9.5);
        let mut at = Vec3::new(column * (0.6 + row * 0.25), 0.5, -0.9 - row * row * 0.2);
        if i % 3 == 0 {
            at.x += (time * 2.0 + i as f32).sin() * 1.5;
            movers.push(Mover {
                instance: all.len() as u32,
                key: u64::from(i) + 1,
            });
        }
        let hue = i as f32 * 0.7;
        let color = [0.0, 2.1, 4.2].map(|p| 0.45 + 0.35 * (hue + p).sin());
        let height = 0.4 + (i * 7 % 5) as f32 * 0.35;
        all.push(place(at, Vec3::new(0.35, height, 0.35), color));
    }
    (all, movers)
}

fn settings(which: usize) -> PostSettings {
    let mut post = PostSettings::preset(Quality::High);
    post.light_scale = LightScale::Real;
    post.exposure.auto = true;
    let auto = PhysicalCamera {
        metered: true,
        ..PhysicalCamera::default()
    };
    let lens = PhysicalCamera {
        aperture: Some(1.8),
        focus: Some(4.0),
        depth_blur: true,
        distortion: 0.02,
        vignetting: 0.5,
        fringe: 0.5,
        flare: 0.5,
        noise: 0.5,
        ..auto
    };
    post.camera = match which {
        0 => None,
        1 => Some(auto),
        2 => Some(lens),
        3 => Some(PhysicalCamera {
            motion_blur: true,
            shutter: Some(1.0 / 48.0),
            ..auto
        }),
        _ => Some(PhysicalCamera {
            motion_blur: true,
            shutter: Some(1.0 / 48.0),
            ..lens
        }),
    };
    post
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or_default()
}

fn main() -> Result<(), Failure> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize, default: u32| -> Result<u32, Failure> {
        Ok(args
            .get(i)
            .map(|a| a.parse())
            .transpose()?
            .unwrap_or(default))
    };
    let (width, height, frames) = (number(0, 1920)?, number(1, 1080)?, number(2, 240)?);
    let mut r = OffscreenRenderer::new(width, height)?;
    let model = ModelData::builtin("@cube").ok_or("cube fourni introuvable")?;
    let cube = r.load_model(&model)?;
    let camera = Camera3d {
        fov_y: 0.7,
        near: 0.05,
        ..Camera3d::look_at(Vec3::new(0.0, 1.3, 1.5), Vec3::new(0.0, 0.7, -4.0))
    };
    let mut times: [BTreeMap<String, Vec<f64>>; 5] = Default::default();
    let mut step = 0u32;
    // Trois tours : une carte qui chauffe ou change de fréquence touche tous les réglages.
    for _ in 0..3 {
        for (which, times) in times.iter_mut().enumerate() {
            let post = settings(which);
            // Le début de chaque tranche laisse l'image et l'exposition se poser.
            let warm = (frames / 4).max(3);
            for i in 0..warm + frames / 3 {
                step += 1;
                let time = step as f32 / 60.0;
                let (instances, movers) = scene(cube, time);
                let frame = Frame3d {
                    post: post.clone(),
                    movers: &movers,
                    continuous: i > 0,
                    dt: 1.0 / 60.0,
                    time,
                    ..Frame3d::new(camera, &instances)
                };
                r.draw_3d(&frame)?;
                r.gpu().wait_idle()?;
                let (gpu, three) = r.gpu_and_renderer_3d()?;
                let profile = three.collect_profile(gpu);
                if i < warm {
                    continue;
                }
                let mut add = |name: &str, ms: f64| {
                    times.entry(name.to_owned()).or_default().push(ms);
                };
                add("total", profile.gpu_ms.into());
                for pass in &profile.passes {
                    if ["appareil", "flous", "composition", "exposition"]
                        .iter()
                        .any(|n| pass.name.contains(n))
                    {
                        add(&pass.name, pass.ms.into());
                    }
                }
            }
        }
    }
    println!("{width} × {height}, qualité haute, médianes (ms)");
    let mut base = 0.0;
    for (which, times) in times.iter_mut().enumerate() {
        let total = times.get_mut("total").map_or(0.0, |t| median(t));
        if which == 0 {
            base = total;
        }
        println!("{} : {total:.3} ({:+.3})", NAMES[which], total - base);
        for (name, values) in times.iter_mut().filter(|(n, _)| *n != "total") {
            println!("    {name} : {:.3}", median(values));
        }
    }
    if let Some(folder) = args.get(3) {
        std::fs::create_dir_all(folder)?;
        for (which, name) in NAMES.iter().enumerate() {
            let post = settings(which);
            let mut image = None;
            for i in 0..12 {
                let (instances, movers) = scene(cube, 5.0 + i as f32 / 60.0);
                image = Some(r.render_3d(&Frame3d {
                    post: post.clone(),
                    movers: &movers,
                    continuous: i > 0,
                    dt: 1.0 / 60.0,
                    ..Frame3d::new(camera, &instances)
                })?);
            }
            if let Some(image) = image {
                let path = std::path::Path::new(folder).join(format!("{}-{name}.png", which + 1));
                std::fs::write(path, image.to_png()?)?;
            }
        }
    }
    Ok(())
}
