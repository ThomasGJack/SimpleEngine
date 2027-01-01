//! Validation phase 95 (Tamis, ombres) : une carte d'ombre inchangée n'est pas redessinée,
//! l'image reste la même qu'avec le cache coupé, et un objet qui bouge redessine ses
//! cartes.
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_render::{
    AntiAliasing, Camera3d, Frame3d, ImageData, MaterialOverride, ModelData, ModelInstance,
    OffscreenRenderer, PointLight, PostSettings, Quality, RenderProfile,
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

/// Réglages déterministes d'une image à l'autre (pas d'exposition automatique, pas de
/// TAA, pas de GI progressive) avec soleil en cascades et ombres ponctuelles.
fn settings(cache: bool) -> PostSettings {
    let mut post = PostSettings::preset(Quality::Medium);
    post.exposure.auto = false;
    post.anti_aliasing = AntiAliasing::None;
    post.gi.enabled = false;
    post.lueur.enabled = false;
    post.reflections.enabled = false;
    post.ssao.enabled = false;
    post.shadows.point_shadows = true;
    // Quatre cartes d'ombre ponctuelles au plus (Myriade en donne plus selon le préréglage).
    post.myriade.shadow_maps = 4;
    post.shadows.cache = cache;
    // Sans attente : l'image doit être exactement celle sans cache.
    post.shadows.far_cascade_interval = 1;
    post.shadows.point_faces_per_frame = 0;
    post
}

struct Scene {
    instances: Vec<ModelInstance>,
    lights: Vec<PointLight>,
    camera: Camera3d,
}

fn scene(r: &mut OffscreenRenderer) -> Scene {
    let cube = r.load_model(&ModelData::cube(1.0, [0.8; 4])).unwrap();
    let ground = r
        .load_model(&ModelData::plane(80.0, [0.4, 0.4, 0.42, 1.0]))
        .unwrap();
    let mut instances = vec![ModelInstance::new(ground, Mat4::IDENTITY)];
    for i in 0..40 {
        let x = (i % 8) as f32 * 4.0 - 14.0;
        let z = (i / 8) as f32 * 4.0 - 8.0;
        instances.push(ModelInstance::new(
            cube,
            Mat4::from_scale_rotation_translation(
                Vec3::new(1.0, 1.0 + (i % 3) as f32, 1.0),
                glam::Quat::IDENTITY,
                Vec3::new(x, 0.5, z),
            ),
        ));
    }
    let lights = vec![
        PointLight {
            position: Vec3::new(-2.0, 2.5, 0.0),
            range: 10.0,
            ..PointLight::default()
        },
        PointLight {
            position: Vec3::new(6.0, 2.5, 4.0),
            range: 10.0,
            ..PointLight::default()
        },
    ];
    let camera = Camera3d {
        far: 300.0,
        ..Camera3d::look_at(Vec3::new(0.0, 8.0, 22.0), Vec3::new(0.0, 0.0, 0.0))
    };
    Scene {
        instances,
        lights,
        camera,
    }
}

/// `continuous` faux : image isolée, toutes les cartes sont redessinées (référence), avec
/// la même stabilisation des cascades que le cache.
fn frame<'a>(s: &'a Scene, instances: &'a [ModelInstance], continuous: bool) -> Frame3d<'a> {
    Frame3d {
        post: settings(true),
        continuous,
        point_lights: &s.lights,
        ..Frame3d::new(s.camera, instances)
    }
}

fn shot(r: &mut OffscreenRenderer, f: &Frame3d<'_>) -> (ImageData, RenderProfile) {
    let image = r.render_3d(f).unwrap();
    (image, r.renderer_3d().unwrap().profile().clone())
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
fn static_shadows_are_kept_and_the_image_does_not_change() {
    let (Some(mut a), Some(mut b)) = (renderer(), renderer()) else {
        return;
    };
    let sa = scene(&mut a);
    let sb = scene(&mut b);
    let mut moved = sa.instances.clone();
    // Le cube 1 avance de 1,5 m à la 4e image.
    moved[1].transform = Mat4::from_translation(Vec3::new(1.5, 0.0, 0.0)) * moved[1].transform;

    let mut last = None;
    for step in 0..5 {
        let inst = if step >= 3 { &moved } else { &sa.instances };
        let (img_a, p) = shot(&mut a, &frame(&sa, inst, true));
        let (img_b, q) = shot(&mut b, &frame(&sb, inst, false));
        let total = p.shadow_maps_rendered + p.shadow_maps_reused + p.shadow_maps_deferred;
        // 3 cascades (moyen) + 2 lumières × 6 faces.
        assert_eq!(total, 15, "{}", p.summary());
        assert_eq!(q.shadow_maps_rendered, 15, "{}", q.summary());
        match step {
            0 => assert_eq!(p.shadow_maps_rendered, 15, "{}", p.summary()),
            1 | 2 | 4 => {
                assert_eq!(p.shadow_maps_rendered, 0, "image {step} : {}", p.summary());
                assert_eq!(p.shadow_drawn, 0, "{}", p.summary());
            }
            _ => {
                // Le cube bougé redessine les cartes qui le voient, pas les autres.
                assert!(p.shadow_maps_rendered > 0, "{}", p.summary());
                assert!(p.shadow_maps_reused > 0, "{}", p.summary());
            }
        }
        let changed = different_pixels(&img_a, &img_b);
        assert!(
            changed <= 2,
            "image {step} : le cache change {changed} pixels"
        );
        last = Some(p);
    }
    assert!(last.unwrap().shadow_maps_reused == 15);
}

#[test]
fn far_cascades_and_point_faces_spread_over_frames() {
    let Some(mut r) = renderer() else {
        return;
    };
    let s = scene(&mut r);
    let mut post = settings(true);
    post.shadows.far_cascade_interval = 4;
    post.shadows.point_faces_per_frame = 3;
    let f = |camera: Camera3d| Frame3d {
        post: post.clone(),
        continuous: true,
        point_lights: &s.lights,
        ..Frame3d::new(camera, &s.instances)
    };
    shot(&mut r, &f(s.camera));
    // Les lumières bougent un peu (moins de 10 % de leur portée) : leurs faces sont à
    // redessiner, trois par image au plus.
    let mut lights = s.lights.clone();
    for l in &mut lights {
        l.position.x += 0.3;
    }
    let moved = Frame3d {
        point_lights: &lights,
        ..f(s.camera)
    };
    let (_, p) = shot(&mut r, &moved);
    assert_eq!(p.shadow_maps_deferred, 9, "{}", p.summary());
    let mut seen = p.shadow_maps_rendered;
    for _ in 0..3 {
        let (_, p) = shot(&mut r, &moved);
        seen += p.shadow_maps_rendered;
    }
    // Toutes les faces finissent par être redessinées.
    assert!(seen >= 12, "{seen}");
}

#[test]
fn shadowed_lights_are_the_ones_near_the_camera() {
    let Some(mut r) = renderer() else {
        return;
    };
    let s = scene(&mut r);
    // Six lumières ombrées : quatre au plus reçoivent une carte, les plus proches, et une
    // lumière hors champ n'en reçoit pas.
    let mut lights: Vec<PointLight> = (0..5)
        .map(|i| PointLight {
            position: Vec3::new(-12.0 + i as f32 * 6.0, 2.0, 2.0),
            range: 6.0,
            ..PointLight::default()
        })
        .collect();
    lights.push(PointLight {
        position: Vec3::new(0.0, 2.0, 80.0), // derrière la caméra
        range: 6.0,
        ..PointLight::default()
    });
    let f = Frame3d {
        post: settings(true),
        continuous: true,
        point_lights: &lights,
        ..Frame3d::new(s.camera, &s.instances)
    };
    let (_, p) = shot(&mut r, &f);
    assert_eq!(p.shadow_maps_rendered, 3 + 4 * 6, "{}", p.summary());
}

/// Une caméra qui marche, un cube qui roule et une vitre : les ombres refaites carré par carré
/// sont celles d'une image isolée, pour une petite part du dessin.
#[test]
fn a_walking_camera_redraws_a_few_pages_and_the_image_does_not_change() {
    let (Some(mut a), Some(mut b)) = (renderer(), renderer()) else {
        return;
    };
    let mut post = settings(true);
    for quality in [Quality::Medium, Quality::High] {
        post.shadows = PostSettings::preset(quality).shadows;
        post.shadows.resolution = 1024;
        post.shadows.far_cascade_interval = 1;
        post.shadows.point_shadows = false;
        let (sa, sb) = (scene(&mut a), scene(&mut b));
        let mut instances = sa.instances.clone();
        instances[9].material = Some(MaterialOverride {
            base_color: [0.9, 0.2, 0.1, 0.4],
            ..MaterialOverride::default()
        });
        let start = instances[3].transform;
        let (mut drawn, mut maps) = (0.0, 0);
        for step in 0..14 {
            let s = step as f32;
            instances[3].transform = Mat4::from_translation(Vec3::new(s * 0.11, 0.0, 0.0)) * start;
            let along = Vec3::new(0.35, 0.02, -0.4) * s;
            let camera = Camera3d::look_at(
                sa.camera.position + along,
                sa.camera.target + along + Vec3::new(s * 0.3, 0.0, 0.0),
            );
            let f = |s, continuous| Frame3d {
                post: post.clone(),
                camera,
                ..frame(s, &instances, continuous)
            };
            let (img_a, p) = shot(&mut a, &f(&sa, step > 0));
            let (img_b, q) = shot(&mut b, &f(&sb, false));
            if step > 0 {
                drawn += p.shadow_sun_drawn;
                maps += 1;
                assert!(p.shadow_drawn < q.shadow_drawn, "{}", p.summary());
            }
            let changed = different_pixels(&img_a, &img_b);
            assert!(
                changed <= 2,
                "{quality:?}, image {step} : {changed} pixels changent\n{}",
                p.summary()
            );
        }
        let each = drawn / maps as f32;
        eprintln!("{quality:?} : {each:.2} carte du soleil redessinée par image");
        assert!(each < 1.0, "{each}");
    }
}
