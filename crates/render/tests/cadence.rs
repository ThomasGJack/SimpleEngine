//! Validation phase 97 (Tamis 7) : la soumission anticipée de Lueur et la répartition de
//! ses cascades sur plusieurs images ne changent pas l'image convergée, et le profil dit
//! ce qui a été fait.
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Quat, Vec3};
use se_render::{
    Camera3d, Frame3d, ImageData, MaterialOverride, ModelData, ModelInstance, OffscreenRenderer,
    PostSettings, Quality,
};

fn renderer() -> Option<OffscreenRenderer> {
    match OffscreenRenderer::new(256, 144) {
        Ok(r) => Some(r),
        Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {e}");
            None
        }
        Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
    }
}

/// Une pièce ouverte : sol, murs, quelques blocs colorés (lumière indirecte visible).
fn room(r: &mut OffscreenRenderer) -> (Vec<ModelInstance>, Camera3d) {
    let cube = r.load_model(&ModelData::cube(1.0, [1.0; 4])).unwrap();
    let ground = r
        .load_model(&ModelData::plane(30.0, [0.6, 0.6, 0.6, 1.0]))
        .unwrap();
    let mut instances = vec![ModelInstance::new(ground, Mat4::IDENTITY)];
    let block = |pos: Vec3, size: Vec3, color: [f32; 3], angle: f32| {
        let mut i = ModelInstance::new(
            cube,
            Mat4::from_scale_rotation_translation(size, Quat::from_rotation_y(angle), pos),
        );
        i.material = Some(MaterialOverride {
            base_color: [color[0], color[1], color[2], 1.0],
            ..MaterialOverride::default()
        });
        i
    };
    instances.push(block(
        Vec3::new(0.0, 2.0, -4.0),
        Vec3::new(10.0, 4.0, 0.3),
        [0.9, 0.2, 0.1],
        0.0,
    ));
    instances.push(block(
        Vec3::new(-4.0, 2.0, 0.0),
        Vec3::new(0.3, 4.0, 8.0),
        [0.1, 0.7, 0.2],
        0.0,
    ));
    for k in 0..12 {
        let a = k as f32 * 0.52;
        instances.push(block(
            Vec3::new(a.cos() * 2.5, 0.5, a.sin() * 2.0 - 1.0),
            Vec3::splat(0.6),
            [0.2 + 0.06 * k as f32, 0.5, 0.9 - 0.05 * k as f32],
            a,
        ));
    }
    // Objets lointains (dans les cascades 1 et 2 de Lueur).
    for k in 0..20 {
        let x = -30.0 + 3.0 * k as f32;
        instances.push(block(
            Vec3::new(x, 1.5, -25.0),
            Vec3::new(1.5, 3.0, 1.5),
            [0.8, 0.8, 0.3],
            0.0,
        ));
    }
    let camera = Camera3d::look_at(Vec3::new(3.0, 2.0, 6.0), Vec3::new(-1.0, 1.0, -2.0));
    (instances, camera)
}

fn settings(early: bool, spread: bool) -> PostSettings {
    let mut post = PostSettings::preset(Quality::Medium);
    post.lueur.enabled = true;
    post.lueur.cascades = 3;
    post.cadence.early_submit = early;
    post.cadence.spread_lueur = spread;
    post
}

/// Rend `frames` images continues, puis lit la dernière.
fn converge(r: &mut OffscreenRenderer, frame: &Frame3d<'_>, frames: u32) -> ImageData {
    for _ in 0..frames {
        r.draw_3d(frame).unwrap();
        r.gpu().wait_idle().unwrap();
    }
    r.render_3d(frame).unwrap()
}

fn different_pixels(a: &ImageData, b: &ImageData) -> usize {
    a.rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba().as_chunks::<4>().0.iter())
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 8))
        .count()
}

#[test]
fn early_submit_and_spread_keep_the_converged_image() {
    let (Some(mut a), Some(mut b)) = (renderer(), renderer()) else {
        return;
    };
    let (instances, camera) = room(&mut a);
    let _ = room(&mut b);
    let reference = Frame3d {
        post: settings(false, false),
        continuous: true,
        ..Frame3d::new(camera, &instances)
    };
    let cadenced = Frame3d {
        post: settings(true, true),
        ..reference.clone()
    };
    let before = converge(&mut a, &reference, 90);
    let p = a.renderer_3d().unwrap().profile().clone();
    assert!(!p.early_submit, "{}", p.summary());
    assert_eq!(p.lueur_cascades_updated, 3);

    let after = converge(&mut b, &cadenced, 90);
    let changed = different_pixels(&before, &after);
    assert!(
        changed * 50 < 256 * 144,
        "soumission anticipée + répartition : {changed} pixels changent"
    );
}

#[test]
fn profile_tells_what_cadence_did() {
    let Some(mut r) = renderer() else {
        return;
    };
    let (instances, camera) = room(&mut r);
    let frame = Frame3d {
        post: settings(true, true),
        continuous: true,
        ..Frame3d::new(camera, &instances)
    };
    // Convergence rapide (trois quarts de seconde) : tout est mis à jour.
    r.draw_3d(&frame).unwrap();
    r.gpu().wait_idle().unwrap();
    let p = r.renderer_3d().unwrap().profile().clone();
    assert!(p.early_submit, "{}", p.summary());
    assert_eq!(p.lueur_cascades_updated, 3);
    // Régime calme : jamais plus de deux cascades par image, et les trois en quatre images.
    for _ in 0..60 {
        r.draw_3d(&frame).unwrap();
        r.gpu().wait_idle().unwrap();
    }
    let mut seen = Vec::new();
    for _ in 0..4 {
        r.draw_3d(&frame).unwrap();
        r.gpu().wait_idle().unwrap();
        let p = r.renderer_3d().unwrap().profile().clone();
        assert!(p.early_submit);
        assert!(
            (1..=2).contains(&p.lueur_cascades_updated),
            "{}",
            p.lueur_cascades_updated
        );
        seen.push(p.lueur_cascades_updated);
    }
    assert_eq!(seen.iter().sum::<u32>(), 4 + 2 + 1, "{seen:?}");

    // Capture isolée : un seul lot (déterministe), toutes les cascades.
    let capture = Frame3d {
        continuous: false,
        ..frame.clone()
    };
    r.render_3d(&capture).unwrap();
    let p = r.renderer_3d().unwrap().profile().clone();
    assert!(!p.early_submit);
    assert_eq!(p.lueur_cascades_updated, 3);
}
