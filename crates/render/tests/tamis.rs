//! Validation phase 91 (Tamis) : le tri des objets par vue ne change pas l'image, écarte
//! la majorité des objets d'une ville vue depuis une rue, et le profil compte juste.
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Quat, Vec3};
use se_render::{
    Camera3d, Frame3d, ImageData, MaterialOverride, ModelData, ModelInstance, NprStyle,
    OffscreenRenderer, PostSettings, Quality, SurfaceLayer, SurfaceLayerKind, SurfaceLayerMask,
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

/// Sphère lisse de `rings` × `segments` (sans couture), base à y = 0.
fn ball(rings: u32, segments: u32) -> ModelData {
    let mut vertices = Vec::new();
    for r in 0..=rings {
        let theta = std::f32::consts::PI * r as f32 / rings as f32;
        for s in 0..segments {
            let phi = std::f32::consts::TAU * s as f32 / segments as f32;
            let n = match r {
                0 => Vec3::Y,
                r if r == rings => Vec3::NEG_Y,
                _ => Vec3::new(
                    theta.sin() * phi.cos(),
                    theta.cos(),
                    theta.sin() * phi.sin(),
                ),
            };
            vertices.push(se_render::Vertex3d {
                position: (n * 0.5 + Vec3::Y * 0.5).to_array(),
                normal: n.to_array(),
                uv: [0.0, 0.0],
            });
        }
    }
    let mut indices = Vec::new();
    for r in 0..rings {
        for s in 0..segments {
            let a = r * segments + s;
            let b = r * segments + (s + 1) % segments;
            indices.extend([a, a + segments, b, b, a + segments, b + segments]);
        }
    }
    let mut model = ModelData::cube(1.0, [1.0; 4]);
    model.meshes[0].vertices = vertices;
    model.meshes[0].indices = indices;
    model
}

/// Phase 92 : niveaux de détail et HLOD gardent l'image et allègent la scène.
#[test]
fn lods_and_hlod_keep_the_image_and_lighten_the_scene() {
    let Some(mut r) = renderer() else {
        return;
    };
    let sphere = r.load_model(&ball(32, 64)).unwrap();
    let ground = r
        .load_model(&ModelData::plane(60.0, [0.35, 0.36, 0.38, 1.0]))
        .unwrap();
    let mut instances = vec![ModelInstance::new(
        ground,
        Mat4::from_scale(Vec3::new(10.0, 1.0, 10.0)),
    )];
    let mut seed = 92u64;
    for _ in 0..4000 {
        let x = (lcg(&mut seed) - 0.5) * 560.0;
        let z = (lcg(&mut seed) - 0.5) * 560.0;
        let s = 0.5 + lcg(&mut seed) * 4.0;
        let mut instance = ModelInstance::new(
            sphere,
            Mat4::from_scale_rotation_translation(
                Vec3::splat(s),
                Quat::IDENTITY,
                Vec3::new(x, 0.0, z),
            ),
        );
        instance.material = Some(MaterialOverride {
            base_color: [lcg(&mut seed), lcg(&mut seed), lcg(&mut seed), 1.0],
            ..MaterialOverride::default()
        });
        instances.push(instance);
    }
    let camera = Camera3d {
        far: 1500.0,
        ..Camera3d::look_at(Vec3::new(-250.0, 20.0, 0.0), Vec3::new(200.0, 0.0, 0.0))
    };
    let mut post = PostSettings::preset(Quality::Low);
    post.culling.hlod_distance = 0.0;
    // Exposition fixe : l'automatique suit la moyenne de l'image et décale tout le ciel d'un
    // niveau de gris pour quelques bords changés.
    post.exposure.auto = false;
    let render = |r: &mut OffscreenRenderer, post: &PostSettings, frames: usize| {
        let mut image = None;
        for _ in 0..frames {
            image = Some(
                r.render_3d(&Frame3d {
                    post: post.clone(),
                    // Une image isolée ne fusionne rien (phase 105) : HLOD = images continues.
                    continuous: post.culling.hlod_distance > 0.0,
                    ..Frame3d::new(camera, &instances)
                })
                .unwrap(),
            );
        }
        (image.unwrap(), r.renderer_3d().unwrap().profile().clone())
    };
    // Niveaux de détail : moins de triangles, même image à un pixel près par objet.
    let mut full = post.clone();
    full.culling.lod_error_px = 0.0;
    let (reference, p_full) = render(&mut r, &full, 1);
    let (lod, p_lod) = render(&mut r, &post, 1);
    assert_eq!(p_full.main_lod, 0, "{}", p_full.summary());
    assert!(p_lod.main_lod > 0, "{}", p_lod.summary());
    assert!(
        p_lod.triangles * 3 < p_full.triangles,
        "{} / {}",
        p_lod.summary(),
        p_full.summary()
    );
    let changed = different_pixels(&reference, &lod);
    // Phase 149 : écart jugé comme l'œil le voit (les bords des sphères changent de quelques
    // niveaux de gris, sans que l'image change).
    let seen = se_render::compare_images(&reference, &lod, Default::default()).unwrap();
    println!(
        "{changed} pixels, écart {:.4}, visibles {:.4}",
        seen.mean, seen.visible
    );
    assert!(
        seen.mean < 0.02 && seen.visible < 0.03,
        "les niveaux de détail changent {changed} pixels, écart moyen {:.4}, visible sur {:.4}",
        seen.mean,
        seen.visible
    );

    // HLOD : les carrés lointains se fusionnent au fil des images.
    let mut hlod = post.clone();
    hlod.culling.hlod_distance = 150.0;
    let (merged, p) = render(&mut r, &hlod, 120);
    assert!(p.hlod_cells > 4, "{}", p.summary());
    assert!(p.hlod_merged > 500, "{}", p.summary());
    assert_eq!(
        p.instances as usize + p.hlod_merged as usize,
        instances.len() + p.hlod_cells as usize
    );
    let changed = different_pixels(&lod, &merged);
    assert!(changed * 50 < 320 * 180, "le HLOD change {changed} pixels");
    // Un objet déplacé dans un carré fusionné : le carré redevient des objets séparés.
    let mut moved = instances.clone();
    let far = moved
        .iter()
        .position(|i| i.transform.w_axis.x > 200.0)
        .unwrap();
    moved[far].transform.w_axis.y += 1.0;
    r.render_3d(&Frame3d {
        post: hlod.clone(),
        continuous: true,
        ..Frame3d::new(camera, &moved)
    })
    .unwrap();
    let after = r.renderer_3d().unwrap().profile().clone();
    assert!(after.hlod_merged < p.hlod_merged, "{}", after.summary());
}

/// Phases 74 et 76 : un objet à couches ou stylisé n'est jamais fusionné dans un HLOD, qui ne
/// garde qu'une couleur par objet.
#[test]
fn layered_and_styled_objects_stay_out_of_the_hlod() {
    let Some(mut r) = renderer() else { return };
    let cube = r.load_model(&ModelData::cube(2.0, [0.8; 4])).unwrap();
    let place = |x: f32, material: Option<MaterialOverride>| {
        let mut i = ModelInstance::new(cube, Mat4::from_translation(Vec3::new(x, 1.0, 0.0)));
        i.material = material;
        i
    };
    let mut layered = MaterialOverride::default();
    layered.layers[0] = Some(SurfaceLayer {
        kind: SurfaceLayerKind::Rust,
        color: [0.4, 0.15, 0.05],
        amount: 1.0,
        mask: SurfaceLayerMask::Bottom,
        scale: 0.5,
        softness: 0.2,
    });
    let styled = MaterialOverride {
        npr: NprStyle::Ink,
        ..MaterialOverride::default()
    };
    let mut merged = |special: Option<MaterialOverride>| {
        // Un seul carré, au-delà de la distance de fusion : 8 objets simples et 4 objets testés.
        let instances: Vec<ModelInstance> = (0..12)
            .map(|k| place(200.0 + k as f32 * 4.0, if k < 4 { special } else { None }))
            .collect();
        let mut post = PostSettings::preset(Quality::Low);
        post.culling.hlod_distance = 100.0;
        let camera = Camera3d {
            far: 500.0,
            ..Camera3d::look_at(Vec3::new(0.0, 10.0, 0.0), Vec3::new(220.0, 0.0, 0.0))
        };
        for _ in 0..20 {
            r.render_3d(&Frame3d {
                post: post.clone(),
                // Une image isolée ne fusionne rien (phase 105) : HLOD = images continues.
                continuous: true,
                ..Frame3d::new(camera, &instances)
            })
            .unwrap();
        }
        r.renderer_3d().unwrap().profile().hlod_merged
    };
    assert_eq!(merged(None), 12);
    assert_eq!(merged(Some(MaterialOverride::default())), 12);
    assert_eq!(merged(Some(layered)), 8);
    assert_eq!(merged(Some(styled)), 8);
}

#[test]
fn every_image_followed_is_timed_on_the_card() {
    let Some(mut r) = renderer() else {
        return;
    };
    let (instances, camera) = city(&mut r);
    let frame = Frame3d {
        post: PostSettings::preset(Quality::Low),
        continuous: true,
        ..Frame3d::new(camera, &instances)
    };
    let (gpu, r3d) = r.gpu_and_renderer_3d().unwrap();
    r3d.follow_gpu_images(gpu);
    let first = r3d.gpu_image() + 1;
    let mut images = Vec::new();
    for _ in 0..12 {
        r.draw_3d(&frame).unwrap();
        // La carte garde au plus une image de retard, comme dans une fenêtre.
        r.gpu().wait_idle().unwrap();
        images.extend(r.renderer_3d().unwrap().take_gpu_images());
    }
    let (gpu, r3d) = r.gpu_and_renderer_3d().unwrap();
    if !r3d.collect_profile(gpu).gpu_timing {
        eprintln!("GPU sans horodatage : rien à suivre");
        return;
    }
    images.extend(r3d.take_gpu_images());
    let numbers: Vec<u64> = images.iter().map(|i| i.image).collect();
    assert_eq!(numbers, (first..first + 12).collect::<Vec<_>>());
    assert!(images.iter().all(|i| i.end_ms > i.start_ms), "{images:?}");
    assert!(
        images.is_sorted_by(|a, b| a.end_ms <= b.start_ms),
        "{images:?}"
    );
}
