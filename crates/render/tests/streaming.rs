//! Validation phase 94 (Tamis 4) : modèles déchargés de la mémoire vidéo sous un budget
//! puis renvoyés à l'approche, sans changer l'image quand le budget suffit ; budget de
//! temps qui baisse la qualité tout seul.
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_render::{
    Camera3d, Frame3d, ImageData, ModelData, ModelId, ModelInstance, OffscreenRenderer,
    PostSettings, Quality,
};

fn renderer() -> Option<OffscreenRenderer> {
    match OffscreenRenderer::new(160, 90) {
        Ok(r) => Some(r),
        Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {e}");
            None
        }
        Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
    }
}

/// Cube texturé unique (damier de 256 pixels : 256 Ko de texture).
fn textured_cube(seed: u32) -> ModelData {
    let side = 256u32;
    let mut rgba = vec![255u8; (side * side * 4) as usize];
    for y in 0..side {
        for x in 0..side {
            let o = ((y * side + x) * 4) as usize;
            let on = ((x / 32) + (y / 32)).is_multiple_of(2);
            rgba[o] = if on { (seed * 40 % 255) as u8 } else { 20 };
            rgba[o + 1] = if on { 200 } else { 30 };
            rgba[o + 2] = if on { (seed * 90 % 255) as u8 } else { 40 };
        }
    }
    let mut data = ModelData::cube(1.0, [1.0; 4]);
    data.images = vec![ImageData::from_rgba(side, side, rgba).unwrap()];
    for m in &mut data.materials {
        m.base_color_texture = Some(0);
    }
    data
}

/// 8 cubes uniques en rangée le long de -Z, tous les 20 m.
fn row(renderer: &mut OffscreenRenderer) -> (Vec<ModelId>, Vec<ModelInstance>) {
    let ids: Vec<ModelId> = (0..8)
        .map(|i| renderer.load_model(&textured_cube(i)).unwrap())
        .collect();
    let instances = ids
        .iter()
        .enumerate()
        .map(|(i, &id)| {
            ModelInstance::new(
                id,
                Mat4::from_translation(Vec3::new(0.0, 0.0, -(i as f32) * 20.0)),
            )
        })
        .collect();
    (ids, instances)
}

/// Caméra à 3 m du cube `i`, tournée vers lui (dos aux cubes déjà passés).
fn camera_at(i: usize) -> Camera3d {
    let z = -(i as f32) * 20.0;
    Camera3d {
        far: 15.0,
        ..Camera3d::look_at(Vec3::new(0.0, 0.5, z + 3.0), Vec3::new(0.0, 0.0, z))
    }
}

/// Caméra à 6 m du centre du cube de 4 m n° `i` (il remplit l'image).
fn near_camera(i: usize) -> Camera3d {
    let z = -(i as f32) * 20.0;
    Camera3d {
        far: 12.0,
        ..Camera3d::look_at(Vec3::new(0.0, 0.0, z + 7.0), Vec3::new(0.0, 0.0, z))
    }
}

fn settings(budget_mb: u32, enabled: bool) -> PostSettings {
    let mut post = PostSettings::preset(Quality::Low);
    post.streaming.enabled = enabled;
    post.streaming.budget_mb = budget_mb;
    post.streaming.keep_seconds = 0.0;
    post.streaming.prefetch_m = 0.0;
    post.culling.min_screen_px = 0.0;
    post
}

#[test]
fn ample_budget_changes_no_pixel() {
    let Some(mut r) = renderer() else { return };
    let (_, instances) = row(&mut r);
    let frame = |enabled| Frame3d {
        post: settings(4096, enabled),
        ..Frame3d::new(camera_at(0), &instances)
    };
    let on = r.render_3d(&frame(true)).unwrap();
    let off = r.render_3d(&frame(false)).unwrap();
    assert_eq!(on.rgba(), off.rgba(), "le streaming a changé l'image");
    let (_, r3d) = r.gpu_and_renderer_3d().unwrap();
    assert_eq!(r3d.profile().streaming.evicted_models, 0);
}

/// Cube unique d'une couleur, texture de 1024 pixels (4 Mo).
fn big_cube(i: u32) -> ModelData {
    let side = 1024u32;
    let mut rgba = vec![255u8; (side * side * 4) as usize];
    for px in rgba.as_chunks_mut::<4>().0 {
        px[0] = (i * 37 % 200 + 40) as u8;
        px[1] = (i * 71 % 200 + 40) as u8;
        px[2] = (i * 13 % 200 + 40) as u8;
    }
    let mut data = ModelData::cube(1.0, [1.0; 4]);
    data.images = vec![ImageData::from_rgba(side, side, rgba).unwrap()];
    for m in &mut data.materials {
        m.base_color_texture = Some(0);
    }
    data
}

#[test]
fn tight_budget_evicts_unseen_models_and_brings_them_back() {
    let Some(mut r) = renderer() else { return };
    // 24 × 4 Mo = 96 Mo de textures pour un budget de 64 Mo (le minimum accepté).
    r.render_3d(&Frame3d {
        post: settings(64, true),
        ..Frame3d::new(camera_at(0), &[])
    })
    .unwrap();
    // Cubes étirés vus à 1 m de leur bout : leurs textures sont voulues à pleine résolution.
    let instances: Vec<ModelInstance> = (0..24u32)
        .map(|i| {
            let id = r.load_model(&big_cube(i)).unwrap();
            ModelInstance::new(
                id,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(1.0, 1.0, 12.0),
                    glam::Quat::IDENTITY,
                    Vec3::new(0.0, 0.0, -(i as f32) * 20.0),
                ),
            )
        })
        .collect();
    let mut evicted_seen = 0;
    for pass in 0..2 {
        // Aller puis retour : les cubes déchargés reviennent quand on les revoit.
        let order: Vec<usize> = if pass == 0 {
            (0..24).collect()
        } else {
            (0..24).rev().collect()
        };
        for i in order {
            let img = r
                .render_3d(&Frame3d {
                    post: settings(64, true),
                    dt: 1.0,
                    ..Frame3d::new(near_camera(i), &instances)
                })
                .unwrap();
            let (_, r3d) = r.gpu_and_renderer_3d().unwrap();
            let st = r3d.profile().streaming.clone();
            assert!(st.enabled);
            assert!(st.resident_mb <= st.budget_mb, "{st:?}");
            assert!(st.peak_mb <= st.budget_mb, "{st:?}");
            assert_eq!(st.pending_models, 0, "cube {i} pas envoyé : {st:?}");
            evicted_seen = evicted_seen.max(st.evicted_models);
            // Le cube vu est dessiné : le centre n'a pas la couleur du fond.
            let center = img.pixel(80, 50).unwrap();
            let corner = img.pixel(2, 2).unwrap();
            assert_ne!(center, corner, "cube {i} absent de l'image");
        }
    }
    assert!(evicted_seen > 0, "rien n'a été déchargé");
    let (_, r3d) = r.gpu_and_renderer_3d().unwrap();
    assert!(r3d.profile().streaming.evictions_total > 0);
    assert!(r3d.profile().streaming.loads_total > 0);
}

#[test]
fn far_textures_get_coarser_to_fit_the_budget() {
    let Some(mut r) = renderer() else { return };
    r.render_3d(&Frame3d {
        post: settings(64, true),
        ..Frame3d::new(camera_at(0), &[])
    })
    .unwrap();
    // 24 cubes tous dans le champ, de près et de loin : 96 Mo à pleine résolution.
    let instances: Vec<ModelInstance> = (0..24u32)
        .map(|i| {
            let id = r.load_model(&big_cube(i)).unwrap();
            ModelInstance::new(
                id,
                Mat4::from_translation(Vec3::new(
                    (i % 6) as f32 * 3.0 - 7.5,
                    0.0,
                    -((i / 6) as f32) * 40.0 - 5.0,
                )),
            )
        })
        .collect();
    let camera = Camera3d {
        far: 500.0,
        ..Camera3d::look_at(Vec3::new(0.0, 1.0, 5.0), Vec3::new(0.0, 0.0, -60.0))
    };
    let mut last = None;
    for _ in 0..30 {
        r.render_3d(&Frame3d {
            post: settings(64, true),
            dt: 0.1,
            ..Frame3d::new(camera, &instances)
        })
        .unwrap();
        let (_, r3d) = r.gpu_and_renderer_3d().unwrap();
        let st = r3d.profile().streaming.clone();
        assert!(st.resident_mb <= st.budget_mb, "{st:?}");
        last = Some(st);
    }
    let st = last.unwrap();
    assert!(st.full_mb > st.budget_mb, "{st:?}");
    assert_eq!(st.pending_models, 0, "{st:?}");
    assert_eq!(st.resident_models, 24, "{st:?}");
}

#[test]
fn budget_lowers_quality_when_frames_are_too_slow() {
    let Some(mut r) = renderer() else { return };
    let cube = r.load_model(&ModelData::cube(1.0, [1.0; 4])).unwrap();
    let instances = vec![ModelInstance::new(cube, Mat4::IDENTITY)];
    let mut post = PostSettings::preset(Quality::High);
    post.budget.enabled = true;
    // Visée impossible (0,01 ms, même pour le temps GPU d'une carte rapide qui fournit des
    // horodatages) : la qualité doit baisser d'au moins un palier.
    post.budget.target_ms = 0.01;
    let camera = Camera3d::look_at(Vec3::new(0.0, 1.0, 4.0), Vec3::ZERO);
    for i in 0..90 {
        r.draw_3d(&Frame3d {
            post: post.clone(),
            continuous: i > 0,
            dt: 1.0 / 30.0,
            ..Frame3d::new(camera, &instances)
        })
        .unwrap();
        r.gpu().wait_idle().unwrap();
    }
    let (_, r3d) = r.gpu_and_renderer_3d().unwrap();
    let b = r3d.profile().budget.clone();
    assert!(b.enabled);
    assert!(b.level >= 1, "{b:?}");
    assert_eq!(b.reductions.len(), b.level as usize);
}
