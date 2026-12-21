//! Validation phase 91 (Tamis) : le tri des objets par vue ne change pas l'image, écarte
//! la majorité des objets d'une ville vue depuis une rue, et le profil compte juste.
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Quat, Vec3};
use se_render::{
    Camera3d, Frame3d, ImageData, MaterialOverride, ModelData, ModelInstance, OffscreenRenderer,
    PostSettings, Quality,
};

fn renderer() -> Option<OffscreenRenderer> {
    match OffscreenRenderer::new(320, 180) {
        Ok(r) => Some(r),
        Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {e}");
            None
        }
        Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
    }
}

fn lcg(state: &mut u64) -> f32 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    ((*state >> 33) as f32) / (1u64 << 31) as f32
}

/// Petite ville : immeubles et objets sur 400 m, caméra tournée vers le bord de la ville.
fn city(renderer: &mut OffscreenRenderer) -> (Vec<ModelInstance>, Camera3d) {
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [1.0; 4]))
        .unwrap();
    let ground = renderer
        .load_model(&ModelData::plane(60.0, [0.35, 0.36, 0.38, 1.0]))
        .unwrap();
    let mut instances = vec![ModelInstance::new(
        ground,
        Mat4::from_scale(Vec3::new(8.0, 1.0, 8.0)),
    )];
    let mut seed = 91u64;
    for i in 0..3000 {
        let x = (lcg(&mut seed) - 0.5) * 400.0;
        let z = (lcg(&mut seed) - 0.5) * 400.0;
        let (w, h) = if i % 10 == 0 {
            (4.0 + lcg(&mut seed) * 6.0, 4.0 + lcg(&mut seed) * 20.0)
        } else {
            let s = 0.05 + lcg(&mut seed) * 0.8;
            (s, s)
        };
        let mut instance = ModelInstance::new(
            cube,
            Mat4::from_scale_rotation_translation(
                Vec3::new(w, h, w),
                Quat::from_rotation_y(lcg(&mut seed) * 6.3),
                Vec3::new(x, h * 0.5, z),
            ),
        );
        instance.material = Some(MaterialOverride {
            base_color: [lcg(&mut seed), lcg(&mut seed), lcg(&mut seed), 1.0],
            ..MaterialOverride::default()
        });
        instances.push(instance);
    }
    let camera = Camera3d {
        far: 1000.0,
        ..Camera3d::look_at(Vec3::new(-120.0, 1.7, 0.0), Vec3::new(-200.0, 3.0, 0.0))
    };
    (instances, camera)
}

fn different_pixels(a: &ImageData, b: &ImageData) -> usize {
    a.rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba().as_chunks::<4>().0.iter())
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 6))
        .count()
}

#[test]
fn culling_keeps_the_image_and_drops_most_of_a_city() {
    let Some(mut r) = renderer() else {
        return;
    };
    let (instances, camera) = city(&mut r);
    let mut post = PostSettings::preset(Quality::Low);
    post.culling.min_screen_px = 0.0;
    let frame = Frame3d {
        post: post.clone(),
        ..Frame3d::new(camera, &instances)
    };
    let culled = r.render_3d(&frame).unwrap();
    let on = r.renderer_3d().unwrap().profile().clone();
    assert_eq!(on.instances as usize, instances.len());
    // La caméra regarde vers le bord : plus de la moitié de la ville est derrière elle.
    assert!(on.main_outside * 2 > on.instances, "{}", on.summary());
    assert!(on.shadow_culled > 0, "{}", on.summary());
    assert_eq!(
        on.main_drawn + on.main_outside + on.main_small,
        on.instances
    );

    let mut off = post.clone();
    off.culling.enabled = false;
    let all = r
        .render_3d(&Frame3d {
            post: off,
            ..Frame3d::new(camera, &instances)
        })
        .unwrap();
    let p = r.renderer_3d().unwrap().profile().clone();
    assert_eq!(p.main_drawn as usize, instances.len(), "{}", p.summary());
    assert_eq!(p.main_outside + p.shadow_culled, 0, "{}", p.summary());
    // Sans seuil de taille, le tri par pyramide ne change aucun pixel.
    let changed = different_pixels(&culled, &all);
    assert!(changed <= 2, "le tri change {changed} pixels");

    // Seuil de taille : des objets minuscules au loin disparaissent, presque sans trace.
    let mut small = post;
    small.culling.min_screen_px = 2.0;
    let thin = r
        .render_3d(&Frame3d {
            post: small,
            ..Frame3d::new(camera, &instances)
        })
        .unwrap();
    let p = r.renderer_3d().unwrap().profile().clone();
    assert!(p.main_small > 0, "{}", p.summary());
    let changed = different_pixels(&culled, &thin);
    assert!(
        changed * 100 < (320 * 180),
        "le seuil de taille change {changed} pixels"
    );
}

#[test]
fn profile_times_passes_when_the_gpu_has_timestamps() {
    let Some(mut r) = renderer() else {
        return;
    };
    let (instances, camera) = city(&mut r);
    let frame = Frame3d {
        post: PostSettings::preset(Quality::Medium),
        continuous: true,
        ..Frame3d::new(camera, &instances)
    };
    for _ in 0..3 {
        r.draw_3d(&frame).unwrap();
        r.gpu().wait_idle().unwrap();
    }
    let (gpu, r3d) = r.gpu_and_renderer_3d().unwrap();
    let p = r3d.collect_profile(gpu).clone();
    assert!(p.cpu_ms > 0.0);
    if p.gpu_timing {
        let names: Vec<&str> = p.passes.iter().map(|x| x.name.as_str()).collect();
        assert!(names.contains(&"ombres"), "{names:?}");
        assert!(
            names.contains(&"scène (opaques, ciel, foules)"),
            "{names:?}"
        );
        // Phase 97 : l'attente du CPU après le lot soumis en avance n'est pas du travail.
        let sum: f32 = p
            .passes
            .iter()
            .filter(|x| !x.name.starts_with("attente du CPU"))
            .map(|x| x.ms)
            .sum();
        assert!(
            (sum - p.gpu_ms).abs() < 0.01 + p.gpu_ms * 0.01,
            "{}",
            p.summary()
        );
    } else {
        eprintln!("GPU sans horodatage : seuls les compteurs sont vérifiés");
    }
    assert!(
        p.main_drawn > 0 && p.main_drawn < p.instances,
        "{}",
        p.summary()
    );
}
