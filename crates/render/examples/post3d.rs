//! Démo et mesure des phases 19 (pipeline HDR et post-traitement) et 20 (ombres, GI, jour/nuit).
//!
//! Captures avant / après de chaque effet et de chaque préréglage :
//! `cargo run -p se_render --release --example post3d -- shots [dossier] [modèle.glb]`
//!
//! Cycle jour / nuit et ombres / GI une par une (phase 20) :
//! `cargo run -p se_render --release --example post3d -- daynight [dossier] [modèle.glb]`
//!
//! Mesure du temps d'image par préréglage (sans relecture des pixels) :
//! `cargo run -p se_render --release --example post3d -- bench [largeur hauteur images]`

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use glam::{Mat4, Vec3};
use se_render::{
    AntiAliasing, Camera3d, Frame3d, ModelData, ModelInstance, OffscreenRenderer, PointLight,
    PostSettings, Quality, ShadowFilter, Sky, Tonemap,
};

fn scene(renderer: &mut OffscreenRenderer, path: &str) -> Result<(Vec<ModelInstance>, Camera3d)> {
    let model = ModelData::from_glb_file(path)?;
    let id = renderer.load_model(&model)?;
    let (min, max) = model.bounds().context("modèle vide")?;
    let center = (min + max) * 0.5;
    let size = (max - min).length();
    let camera = Camera3d {
        far: size * 4.0,
        ..Camera3d::look_at(
            center + Vec3::new(0.32, 0.16, 0.42) * size,
            center - Vec3::new(0.0, (max.y - min.y) * 0.2, 0.0),
        )
    };
    Ok((vec![ModelInstance::new(id, Mat4::IDENTITY)], camera))
}

/// Variantes « une seule chose change » par rapport à la référence sans effet.
fn variants() -> Vec<(&'static str, PostSettings)> {
    let off = PostSettings::off();
    let with = |f: &dyn Fn(&mut PostSettings)| {
        let mut s = off.clone();
        f(&mut s);
        s
    };
    let mut out = vec![("00_sans_effet", off.clone())];
    out.push((
        "01_bloom",
        with(&|s| {
            s.bloom.enabled = true;
            s.bloom.intensity = 0.25;
            s.bloom.threshold = 0.8;
        }),
    ));
    out.push(("02_exposition_auto", with(&|s| s.exposure.auto = true)));
    out.push(("03_agx", with(&|s| s.tonemap = Tonemap::Agx)));
    out.push((
        "04_etalonnage_chaud",
        with(&|s| {
            s.color_grading.enabled = true;
            s.color_grading.temperature = 0.8;
            s.color_grading.saturation = 1.25;
            s.color_grading.contrast = 1.1;
        }),
    ));
    out.push((
        "05_vignette",
        with(&|s| {
            s.vignette.enabled = true;
            s.vignette.intensity = 0.6;
        }),
    ));
    out.push((
        "06_grain",
        with(&|s| {
            s.grain.enabled = true;
            s.grain.intensity = 0.6;
        }),
    ));
    out.push((
        "07_aberration",
        with(&|s| {
            s.chromatic_aberration.enabled = true;
            s.chromatic_aberration.intensity = 1.0;
        }),
    ));
    out.push((
        "08_profondeur_de_champ",
        with(&|s| {
            s.depth_of_field.enabled = true;
            s.depth_of_field.focus_distance = 12.0;
            s.depth_of_field.focus_range = 4.0;
            s.depth_of_field.max_blur = 10.0;
        }),
    ));
    out.push((
        "09_ssao",
        with(&|s| {
            s.ssao.enabled = true;
            s.ssao.intensity = 1.5;
        }),
    ));
    out.push((
        "10_ssr",
        with(&|s| {
            s.ssr.enabled = true;
            s.ssr.intensity = 1.0;
        }),
    ));
    out.push(("11_fxaa", with(&|s| s.anti_aliasing = AntiAliasing::Fxaa)));
    out.push(("12_smaa", with(&|s| s.anti_aliasing = AntiAliasing::Smaa)));
    out.push(("13_msaa4", with(&|s| s.msaa = 4)));
    out.push((
        "14_echelle_50",
        with(&|s| {
            s.render_scale = 0.5;
            s.sharpen = 0.5;
        }),
    ));
    for q in Quality::ALL {
        let name: &'static str = match q {
            Quality::Low => "20_prereglage_bas",
            Quality::Medium => "21_prereglage_moyen",
            Quality::High => "22_prereglage_haut",
            Quality::Ultra => "23_prereglage_ultra",
        };
        out.push((name, PostSettings::preset(q)));
    }
    out
}

fn shots(dir: &Path, model: &str) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut renderer = OffscreenRenderer::new(960, 540)?;
    println!("GPU : {}", renderer.gpu().adapter_summary());
    let (instances, camera) = scene(&mut renderer, model)?;
    for (name, post) in variants() {
        // Plusieurs images continues : TAA et exposition auto convergent.
        let frames = if post.anti_aliasing == AntiAliasing::Taa || post.motion_blur.enabled {
            12
        } else {
            1
        };
        let mut image = None;
        for i in 0..frames {
            let frame = Frame3d {
                post: post.clone(),
                continuous: i > 0,
                dt: 1.0 / 60.0,
                time: i as f32 / 60.0,
                ..Frame3d::new(camera, &instances)
            };
            image = Some(renderer.render_3d(&frame)?);
        }
        let path = dir.join(format!("{name}.png"));
        if let Some(image) = image {
            std::fs::write(&path, image.to_png()?)?;
        }
        println!("{}", path.display());
    }
    Ok(())
}

/// Ciel physique (phase 22) à l'heure `hours` : même course du soleil que
/// `se_ecs::Environment` (lever à l'est à 6 h, coucher à l'ouest à 18 h, été).
fn sky_at(hours: f32) -> Sky {
    let angle = (hours - 6.0) / 12.0 * std::f32::consts::PI;
    let elevation = angle.sin() * 65f32.to_radians();
    let to_sun = Vec3::new(angle.cos(), elevation.sin().max(-0.4), -0.35);
    Sky {
        sun_direction: -to_sun.normalize(),
        ..Sky::default()
    }
}

fn daynight(dir: &Path, model: &str) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut renderer = OffscreenRenderer::new(960, 540)?;
    println!("GPU : {}", renderer.gpu().adapter_summary());
    let (instances, camera) = scene(&mut renderer, model)?;
    let center = (camera.target + camera.position) * 0.5;
    let torch = [PointLight {
        position: Vec3::new(center.x, camera.target.y + 1.5, center.z),
        ..PointLight::default()
    }];
    let medium = PostSettings::preset(Quality::Medium);
    let mut save = |name: &str, frame: &Frame3d<'_>| -> Result<()> {
        let image = renderer.render_3d(frame)?;
        let path = dir.join(format!("{name}.png"));
        std::fs::write(&path, image.to_png()?)?;
        println!("{}", path.display());
        Ok(())
    };
    for hours in [6.0, 8.0, 12.0, 17.0, 19.0, 23.0] {
        let sky = sky_at(hours);
        let frame = Frame3d {
            light: sky.light(),
            sky: Some(sky),
            point_lights: if (7.0..18.0).contains(&hours) {
                &[]
            } else {
                &torch
            },
            post: medium.clone(),
            ..Frame3d::new(camera, &instances)
        };
        save(&format!("heure_{hours:02.0}h"), &frame)?;
    }
    let sky = sky_at(16.0);
    let with = |f: &dyn Fn(&mut PostSettings)| {
        let mut s = medium.clone();
        f(&mut s);
        s
    };
    let variants = [
        ("30_moyen", medium.clone()),
        ("31_sans_ombres", with(&|s| s.shadows.enabled = false)),
        ("32_pcss", with(&|s| s.shadows.filter = ShadowFilter::Pcss)),
        ("33_sans_gi", with(&|s| s.gi.enabled = false)),
        ("34_sans_reflets", with(&|s| s.reflections.enabled = false)),
        (
            "35_sans_ombres_contact",
            with(&|s| s.contact_shadows.enabled = false),
        ),
    ];
    for (name, post) in variants {
        let frame = Frame3d {
            light: sky.light(),
            sky: Some(sky),
            post,
            ..Frame3d::new(camera, &instances)
        };
        save(name, &frame)?;
    }
    Ok(())
}

fn bench(width: u32, height: u32, frames: u32, model: &str) -> Result<()> {
    let mut renderer = OffscreenRenderer::new(width, height)?;
    println!(
        "GPU : {} — {width}×{height}, {frames} images",
        renderer.gpu().adapter_summary()
    );
    let detected = renderer.renderer_3d()?.detected_quality();
    println!("préréglage détecté : {}", detected.name());
    let (instances, camera) = scene(&mut renderer, model)?;
    let torch = [PointLight {
        position: camera.target + Vec3::Y * 1.5,
        ..PointLight::default()
    }];
    let mut runs: Vec<(String, PostSettings, bool)> = Quality::ALL
        .into_iter()
        .map(|q| (q.name().to_owned(), PostSettings::preset(q), true))
        .collect();
    // Décomposition du coût du préréglage « moyen » (un effet retiré à la fois).
    let medium = PostSettings::preset(Quality::Medium);
    let without = |f: &dyn Fn(&mut PostSettings)| {
        let mut s = medium.clone();
        f(&mut s);
        s
    };
    runs.push(("moyen sans ciel".into(), medium.clone(), false));
    runs.push((
        "moyen sans ombres".into(),
        without(&|s| s.shadows.enabled = false),
        true,
    ));
    runs.push((
        "moyen sans GI".into(),
        without(&|s| s.gi.enabled = false),
        true,
    ));
    runs.push((
        "moyen sans reflets".into(),
        without(&|s| s.reflections.enabled = false),
        true,
    ));
    runs.push((
        "moyen sans SSAO".into(),
        without(&|s| s.ssao.enabled = false),
        true,
    ));
    for (name, post, with_sky) in runs {
        let mut times = Vec::with_capacity(frames as usize);
        for i in 0..frames + 5 {
            let orbit = Mat4::from_rotation_y(i as f32 * 0.01);
            let cam = Camera3d {
                position: orbit.transform_point3(camera.position - camera.target) + camera.target,
                ..camera
            };
            // Cycle jour / nuit complet pendant la mesure (sans précalcul).
            let sky = sky_at(i as f32 * 24.0 / frames.max(1) as f32);
            let night = sky.night() > 0.5;
            let frame = Frame3d {
                post: post.clone(),
                continuous: i > 0,
                light: sky.light(),
                sky: with_sky.then_some(sky),
                point_lights: if night { &torch } else { &[] },
                ..Frame3d::new(cam, &instances)
            };
            let start = Instant::now();
            renderer.render_3d_wait(&frame)?;
            if i >= 5 {
                times.push(start.elapsed().as_secs_f64() * 1000.0);
            }
        }
        times.sort_by(f64::total_cmp);
        let avg = times.iter().sum::<f64>() / times.len().max(1) as f64;
        let p95 = times[(times.len() * 95 / 100).min(times.len() - 1)];
        println!(
            "{name:<20} moyenne {avg:6.2} ms ({:5.0} FPS), 95e centile {p95:6.2} ms",
            1000.0 / avg
        );
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("bench") => {
            let n = |i: usize, d: u32| args.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
            bench(
                n(1, 1920),
                n(2, 1080),
                n(3, 120),
                "assets/models/village.glb",
            )
        }
        Some("daynight") => {
            let dir = args
                .get(1)
                .map_or_else(|| PathBuf::from("daynight"), PathBuf::from);
            let model = args
                .get(2)
                .map_or("assets/models/village.glb", String::as_str);
            daynight(&dir, model)
        }
        _ => {
            let dir = args
                .get(1)
                .map_or_else(|| PathBuf::from("post3d"), PathBuf::from);
            let model = args
                .get(2)
                .map_or("assets/models/village.glb", String::as_str);
            shots(&dir, model)
        }
    }
}
