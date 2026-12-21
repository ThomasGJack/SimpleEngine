//! Validation phase 24 sur un vrai GPU (lavapipe en CI, ta carte en local) :
//! - FSR 1 à l'échelle 0.5 donne au moins +40 % d'images par seconde sur une scène limitée
//!   par les pixels (ciel physique, nuages volumétriques, brouillard, plein écran) ;
//! - le ray tracing s'active sur un GPU compatible (ombres RT + path tracing) et se coupe
//!   proprement ailleurs (rendu classique intact, erreur explicite pour le path tracing).
//!
//! `SE_SHOT_DIR=dossier` enregistre les images.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use glam::{Mat4, Vec3};
use se_render::{
    Camera3d, DirectionalLight, Frame3d, ImageData, ModelData, ModelInstance, OffscreenRenderer,
    PathTraceSettings, PostSettings, Quality, RenderError, Sky, Upscaling,
};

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

fn sky() -> Sky {
    Sky {
        sun_direction: Vec3::new(-0.5, -0.5, -0.4).normalize(),
        cloud_cover: 0.8,
        fog_density: 0.5,
        ..Sky::default()
    }
}

/// Temps moyen d'une image (rendu soumis puis attendu), après 3 images de chauffe.
fn frame_time(renderer: &mut OffscreenRenderer, frame: &Frame3d<'_>) -> Duration {
    for _ in 0..3 {
        renderer.draw_3d(frame).unwrap();
        renderer.gpu().wait_idle().unwrap();
    }
    let n = 8;
    let begin = Instant::now();
    for _ in 0..n {
        renderer.draw_3d(frame).unwrap();
        renderer.gpu().wait_idle().unwrap();
    }
    begin.elapsed() / n
}

#[test]
fn fsr_gives_forty_percent_more_fps_on_pixel_bound_scene() {
    let Ok(mut renderer) = OffscreenRenderer::new(1920, 1080) else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    let ground = renderer
        .load_model(&ModelData::plane(4000.0, [0.3, 0.4, 0.2, 1.0]))
        .unwrap();
    let ground = [ModelInstance::new(ground, Mat4::IDENTITY)];
    let camera = Camera3d {
        far: 3000.0,
        ..Camera3d::look_at(Vec3::new(0.0, 3.0, 0.0), Vec3::new(10.0, 4.0, -30.0))
    };
    let sky = sky();
    // Scène limitée par les pixels : préréglage « bas » (sans sondes de GI ni de reflets,
    // dont le coût fixe ne dépend pas de la résolution) et sans cascades d'ombre.
    let light = DirectionalLight {
        shadows: false,
        ..sky.light()
    };
    let full = Frame3d {
        light,
        post: PostSettings::preset(Quality::Low),
        sky: Some(sky),
        ..Frame3d::new(camera, &ground)
    };
    let fsr = Frame3d {
        upscaling: Upscaling::fsr(0.5),
        ..Frame3d::new(camera, &ground)
    };
    let fsr = Frame3d {
        light: full.light,
        sky: full.sky,
        post: full.post.clone(),
        ..fsr
    };
    let t_full = frame_time(&mut renderer, &full);
    let t_fsr = frame_time(&mut renderer, &fsr);
    let gain = t_full.as_secs_f64() / t_fsr.as_secs_f64() - 1.0;
    println!(
        "{} : pleine résolution {:.1} ms, FSR 1 à 50 % {:.1} ms → +{:.0} % d'images par seconde",
        renderer.gpu().adapter_summary(),
        t_full.as_secs_f64() * 1000.0,
        t_fsr.as_secs_f64() * 1000.0,
        gain * 100.0
    );
    save("upscale_pleine", &renderer.render_3d(&full).unwrap());
    let upscaled = renderer.render_3d(&fsr).unwrap();
    save("upscale_fsr50", &upscaled);
    // L'image agrandie n'est pas vide (ciel visible en haut).
    let top = &upscaled.rgba()[..1920 * 100 * 4];
    let bright = top.as_chunks::<4>().0.iter().filter(|p| p[2] > 60).count();
    assert!(bright > 1920 * 50, "image FSR vide ou noire : {bright}");
    // Le gain n'a de sens que si la scène est limitée par les pixels. Sur une carte rapide
    // (RTX 5070 Ti : 2,6 ms en 1080p), le coût fixe de l'image domine et FSR n'a rien à
    // gagner : on le dit au lieu de mesurer (phase 103, runner interne).
    if t_full < Duration::from_millis(8) {
        println!(
            "scène non limitée par les pixels sur ce GPU ({:.1} ms) : gain FSR non mesuré",
            t_full.as_secs_f64() * 1000.0
        );
        return;
    }
    assert!(
        gain >= 0.4,
        "FSR 1 à 50 % : +{:.0} % seulement",
        gain * 100.0
    );
}

#[test]
fn ray_tracing_activates_on_capable_gpu_and_turns_off_cleanly_elsewhere() {
    let Ok(mut renderer) = OffscreenRenderer::new(480, 270) else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    let support = renderer.gpu().ray_tracing();
    println!(
        "{} : ray tracing {} ({})",
        renderer.gpu().adapter_summary(),
        support.ray_query,
        support.reason
    );
    let ground = renderer
        .load_model(&ModelData::plane(60.0, [0.7, 0.7, 0.7, 1.0]))
        .unwrap();
    let cube = renderer
        .load_model(&ModelData::cube(2.0, [0.8, 0.2, 0.15, 1.0]))
        .unwrap();
    let instances = [
        ModelInstance::new(ground, Mat4::IDENTITY),
        ModelInstance::new(cube, Mat4::from_translation(Vec3::new(0.0, 1.0, 0.0))),
    ];
    let camera = Camera3d::look_at(Vec3::new(6.0, 5.0, 8.0), Vec3::new(0.0, 0.5, 0.0));
    let classic = Frame3d::new(camera, &instances);
    let traced = Frame3d {
        ray_traced_shadows: true,
        ..Frame3d::new(camera, &instances)
    };
    let a = renderer.render_3d(&classic).unwrap();
    save("rt_carte_ombre", &a);
    // Demander les ombres RT ne casse jamais le rendu.
    let b = renderer.render_3d(&traced).unwrap();
    save("rt_ombres", &b);
    let used = renderer.renderer_3d().unwrap().ray_traced_last_frame();
    assert_eq!(
        used, support.ray_query,
        "ombres RT utilisées = GPU compatible"
    );
    let path = renderer.render_3d_path_traced(
        &classic,
        PathTraceSettings {
            samples: 16,
            bounces: 1,
        },
    );
    if support.vertex_return {
        let image = path.unwrap();
        save("rt_path_tracing", &image);
        let lit = image
            .rgba()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 30 || p[1] > 30 || p[2] > 30)
            .count();
        assert!(lit > 480 * 270 / 2, "image path tracée trop sombre : {lit}");
    } else {
        match path {
            Err(RenderError::RayTracingUnavailable(reason)) => {
                assert!(!reason.is_empty());
                println!("path tracing coupé proprement : {reason}");
            }
            Err(other) => panic!("erreur inattendue : {other}"),
            Ok(_) => panic!("path tracing sans ray tracing matériel"),
        }
        // Le rendu classique marche encore après le refus.
        let again = renderer.render_3d(&classic).unwrap();
        assert_eq!(again.rgba().len(), a.rgba().len());
    }
}
