//! Validation phase 96 (Tamis) : post-traitement plus léger et upscaling temporel.
//!
//! - La passe finale fusionnée avec la composition ou l'AA ne change aucun pixel.
//! - SSAO et SSR en demi-résolution restent proches de la pleine résolution.
//! - L'upscaling temporel (TAAU) à 50 % est plus fidèle qu'un FSR 1 au même rapport, en
//!   prenant pour référence une image suréchantillonnée.
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
//! `SE_SHOT_DIR=dossier` enregistre les images.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use glam::{Mat4, Quat, Vec3};
use se_render::{
    AntiAliasing, Camera3d, Frame3d, ImageData, MaterialOverride, ModelData, ModelInstance,
    OffscreenRenderer, PostSettings, Quality, Upscaling,
};

const W: u32 = 320;
const H: u32 = 180;

fn renderer() -> Option<OffscreenRenderer> {
    match OffscreenRenderer::new(W, H) {
        Ok(r) => Some(r),
        Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {e}");
            None
        }
        Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
    }
}

fn save(name: &str, image: &ImageData) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            PathBuf::from(dir).join(format!("{name}.png")),
            image.to_png().unwrap(),
        )
        .unwrap();
    }
}

fn lcg(state: &mut u64) -> f32 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    ((*state >> 33) as f32) / (1u64 << 31) as f32
}

/// Rue avec beaucoup de détails fins (poteaux, petits objets, arêtes) : là où l'upscaling
/// et l'anticrénelage se voient.
fn street(renderer: &mut OffscreenRenderer) -> (Vec<ModelInstance>, Camera3d) {
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [1.0; 4]))
        .unwrap();
    let ground = renderer
        .load_model(&ModelData::plane(60.0, [0.45, 0.45, 0.47, 1.0]))
        .unwrap();
    let mut instances = vec![ModelInstance::new(ground, Mat4::IDENTITY)];
    let mut seed = 96u64;
    for i in 0..400 {
        let x = (lcg(&mut seed) - 0.5) * 40.0;
        let z = -lcg(&mut seed) * 50.0;
        let (sx, sy, sz) = match i % 4 {
            // Poteaux fins : moins d'un pixel de large au loin.
            0 => (0.06, 1.5 + lcg(&mut seed) * 3.0, 0.06),
            // Murets et caisses.
            1 => (1.5, 0.4 + lcg(&mut seed), 0.2),
            _ => {
                let s = 0.2 + lcg(&mut seed) * 0.8;
                (s, s, s)
            }
        };
        let mut instance = ModelInstance::new(
            cube,
            Mat4::from_scale_rotation_translation(
                Vec3::new(sx, sy, sz),
                Quat::from_rotation_y(lcg(&mut seed) * 6.3),
                Vec3::new(x, sy * 0.5, z),
            ),
        );
        instance.material = Some(MaterialOverride {
            base_color: [
                0.2 + lcg(&mut seed) * 0.8,
                0.2 + lcg(&mut seed) * 0.8,
                0.2 + lcg(&mut seed) * 0.8,
                1.0,
            ],
            metallic: if i % 7 == 0 { 0.9 } else { 0.0 },
            roughness: 0.15 + lcg(&mut seed) * 0.8,
            ..MaterialOverride::default()
        });
        instances.push(instance);
    }
    let camera = Camera3d::look_at(Vec3::new(0.5, 1.7, 6.0), Vec3::new(0.0, 1.0, -20.0));
    (instances, camera)
}

/// Réglages légers pour un GPU logiciel : préréglage moyen sans Lueur ni sondes, exposition
/// fixe (image stable d'une image à l'autre).
fn settings() -> PostSettings {
    let mut s = PostSettings::preset(Quality::Medium);
    s.lueur.enabled = false;
    s.gi.enabled = false;
    s.reflections.enabled = false;
    s.exposure.auto = false;
    s.vignette.enabled = false;
    s
}

/// Rend `frames` images continues (caméra immobile) puis lit la dernière.
fn converge(renderer: &mut OffscreenRenderer, frame: &Frame3d<'_>, frames: u32) -> ImageData {
    let mut f = frame.clone();
    f.continuous = false;
    renderer.draw_3d(&f).unwrap();
    f.continuous = true;
    for _ in 1..frames {
        renderer.draw_3d(&f).unwrap();
    }
    renderer.render_3d(&f).unwrap()
}

/// Écart moyen par canal (0..255) et écart maximal.
fn diff(a: &ImageData, b: &ImageData) -> (f64, u8) {
    let mut sum = 0u64;
    let mut max = 0u8;
    for (x, y) in a
        .rgba()
        .iter()
        .zip(b.rgba())
        .enumerate()
        .filter(|(i, _)| i % 4 != 3)
        .map(|(_, p)| p)
    {
        let d = x.abs_diff(*y);
        sum += u64::from(d);
        max = max.max(d);
    }
    (sum as f64 / (a.rgba().len() as f64 * 0.75), max)
}

/// Rapport signal / bruit de crête (dB) entre deux images.
fn psnr(a: &ImageData, b: &ImageData) -> f64 {
    let mut sq = 0.0f64;
    let mut n = 0.0f64;
    for (i, (x, y)) in a.rgba().iter().zip(b.rgba()).enumerate() {
        if i % 4 == 3 {
            continue;
        }
        let d = f64::from(*x) - f64::from(*y);
        sq += d * d;
        n += 1.0;
    }
    10.0 * (255.0 * 255.0 / (sq / n).max(1e-9)).log10()
}

#[test]
fn fused_final_pass_changes_no_pixel() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (instances, camera) = street(&mut renderer);
    for aa in [AntiAliasing::None, AntiAliasing::Fxaa, AntiAliasing::Smaa] {
        let mut post = settings();
        post.anti_aliasing = aa;
        let fused = Frame3d {
            post: post.clone(),
            ..Frame3d::new(camera, &instances)
        };
        // Netteté invisible (< 1/255) : garde la passe finale séparée d'avant la phase 96.
        post.sharpen = 1e-4;
        let separate = Frame3d {
            post,
            ..Frame3d::new(camera, &instances)
        };
        let a = renderer.render_3d(&fused).unwrap();
        let b = renderer.render_3d(&separate).unwrap();
        let (mean, max) = diff(&a, &b);
        println!("{aa:?} : passe finale fusionnée, écart moyen {mean:.4}, max {max}");
        assert!(
            max <= 1,
            "{aa:?} : la fusion change l'image (écart max {max})"
        );
    }
}

#[test]
fn half_res_effects_stay_close_to_full_res() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (instances, camera) = street(&mut renderer);
    let mut post = settings();
    post.ssr.enabled = true;
    post.anti_aliasing = AntiAliasing::Fxaa;
    let half = Frame3d {
        post: post.clone(),
        ..Frame3d::new(camera, &instances)
    };
    post.half_res_effects = false;
    let full = Frame3d {
        post,
        ..Frame3d::new(camera, &instances)
    };
    let a = renderer.render_3d(&half).unwrap();
    let b = renderer.render_3d(&full).unwrap();
    save("p96_effets_demi", &a);
    save("p96_effets_pleins", &b);
    let (mean, max) = diff(&a, &b);
    let db = psnr(&a, &b);
    println!("SSAO + SSR demi-résolution / pleine : écart moyen {mean:.3}, max {max}, {db:.1} dB");
    assert!(
        mean < 2.0,
        "demi-résolution trop différente : écart moyen {mean:.3}"
    );
    assert!(db > 32.0, "demi-résolution trop différente : {db:.1} dB");
}

#[test]
fn temporal_upscaling_beats_fsr1_at_half_resolution() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (instances, camera) = street(&mut renderer);
    // Référence : suréchantillonnage ×2 par axe (16 échantillons par pixel de sortie avec
    // la TAA convergée).
    let mut reference_post = settings();
    reference_post.render_scale = 2.0;
    reference_post.anti_aliasing = AntiAliasing::Taa;
    let reference = Frame3d {
        post: reference_post,
        ..Frame3d::new(camera, &instances)
    };
    let reference = converge(&mut renderer, &reference, 16);

    let mut fsr_post = settings();
    fsr_post.anti_aliasing = AntiAliasing::Smaa;
    let fsr = Frame3d {
        post: fsr_post.clone(),
        upscaling: Upscaling::fsr(0.5),
        ..Frame3d::new(camera, &instances)
    };
    let fsr = converge(&mut renderer, &fsr, 4);
    let bilinear = Frame3d {
        post: {
            let mut p = fsr_post;
            p.render_scale = 0.5;
            p
        },
        ..Frame3d::new(camera, &instances)
    };
    let bilinear = converge(&mut renderer, &bilinear, 4);
    let taau = Frame3d {
        post: settings(),
        upscaling: Upscaling::temporal(0.5),
        ..Frame3d::new(camera, &instances)
    };
    let taau = converge(&mut renderer, &taau, 48);
    let native = Frame3d {
        post: {
            let mut p = settings();
            p.anti_aliasing = AntiAliasing::Taa;
            p
        },
        ..Frame3d::new(camera, &instances)
    };
    let native = converge(&mut renderer, &native, 32);

    save("p96_reference_x2", &reference);
    save("p96_fsr1_50", &fsr);
    save("p96_bilineaire_50", &bilinear);
    save("p96_taau_50", &taau);
    save("p96_taa_natif", &native);
    let (p_fsr, p_bil, p_taau, p_native) = (
        psnr(&fsr, &reference),
        psnr(&bilinear, &reference),
        psnr(&taau, &reference),
        psnr(&native, &reference),
    );
    println!(
        "{} : fidélité à la référence ×2 — bilinéaire 50 % {p_bil:.2} dB, FSR 1 50 % {p_fsr:.2} dB, TAAU 50 % {p_taau:.2} dB, TAA native {p_native:.2} dB",
        renderer.gpu().adapter_summary()
    );
    assert!(
        p_taau > p_fsr,
        "TAAU 50 % ({p_taau:.2} dB) moins fidèle que FSR 1 50 % ({p_fsr:.2} dB)"
    );
    assert!(p_taau > p_bil, "TAAU moins fidèle que le bilinéaire");
}

/// Prix d'une baisse de la qualité automatique : l'image qui change de palier recrée des cibles.
#[test]
#[ignore = "mesure"]
fn what_a_quality_step_costs() {
    let mut r = OffscreenRenderer::new(1920, 1080).unwrap();
    let (instances, camera) = street(&mut r);
    let base = PostSettings::preset(Quality::High);
    let mut frame = Frame3d::new(camera, &instances);
    frame.post = base.clone();
    converge(&mut r, &frame, 3);
    for level in 1..=6 {
        frame.post = base.clone();
        se_render::apply_level(&mut frame.post, level);
        for image in 0..3 {
            // Carte au repos : le temps relevé est celui du processeur seul.
            r.gpu()
                .device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            r.draw_3d(&frame).unwrap();
            let p = r.renderer_3d().unwrap().profile();
            let mut stages = p.cpu_stages.clone();
            stages.sort_by(|a, b| b.ms.total_cmp(&a.ms));
            let list: Vec<String> = (stages.iter().take(5))
                .map(|s| format!("{} {:.2}", s.name, s.ms))
                .collect();
            println!(
                "palier {level}, image {image} : {:.2} ms, shaders {} en {:.1} ms ; {}",
                p.cpu_ms,
                p.pipelines_created,
                p.pipelines_ms,
                list.join(", ")
            );
        }
    }
}
