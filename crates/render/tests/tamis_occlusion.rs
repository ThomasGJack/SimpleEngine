//! Validation phase 93 (Tamis 3) : les objets cachés derrière un mur ou des immeubles ne
//! sont plus dessinés (occlusion Hi-Z et dessin indirect sur le GPU), sans changer l'image.
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Quat, Vec3};
use se_render::{
    Camera3d, Frame3d, ImageData, MaterialOverride, ModelData, ModelId, ModelInstance,
    OffscreenRenderer, PostSettings, Quality, RenderProfile,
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

fn tinted(model: ModelId, transform: Mat4, seed: &mut u64) -> ModelInstance {
    let mut i = ModelInstance::new(model, transform);
    i.material = Some(MaterialOverride {
        base_color: [lcg(seed), lcg(seed), lcg(seed), 1.0],
        ..MaterialOverride::default()
    });
    i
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

/// Rend `instances` avec et sans occlusion ; renvoie les deux images et le profil avec.
fn compare(
    r: &mut OffscreenRenderer,
    instances: &[ModelInstance],
    camera: Camera3d,
) -> (ImageData, ImageData, RenderProfile) {
    let mut post = PostSettings::preset(Quality::Low);
    post.culling.min_screen_px = 0.0;
    post.culling.occlusion = true;
    let with = r
        .render_3d(&Frame3d {
            post: post.clone(),
            ..Frame3d::new(camera, instances)
        })
        .unwrap();
    let (gpu, r3d) = r.gpu_and_renderer_3d().unwrap();
    let profile = r3d.collect_profile(gpu).clone();
    post.culling.occlusion = false;
    let without = r
        .render_3d(&Frame3d {
            post,
            ..Frame3d::new(camera, instances)
        })
        .unwrap();
    let off = r.renderer_3d().unwrap().profile().clone();
    assert!(
        !off.occlusion && off.main_occluded == 0,
        "{}",
        off.summary()
    );
    (with, without, profile)
}

#[test]
fn objects_behind_a_wall_are_not_drawn() {
    let Some(mut r) = renderer() else {
        return;
    };
    let cube = r.load_model(&ModelData::cube(1.0, [1.0; 4])).unwrap();
    let ground = r
        .load_model(&ModelData::plane(60.0, [0.35, 0.36, 0.38, 1.0]))
        .unwrap();
    let mut seed = 93u64;
    let mut instances = vec![
        ModelInstance::new(ground, Mat4::IDENTITY),
        // Mur de 60 m × 30 m à 10 m de la caméra : il couvre tout l'écran.
        tinted(
            cube,
            Mat4::from_scale_rotation_translation(
                Vec3::new(60.0, 30.0, 1.0),
                Quat::IDENTITY,
                Vec3::new(0.0, 15.0, 0.0),
            ),
            &mut seed,
        ),
    ];
    // 500 cubes derrière le mur.
    for _ in 0..500 {
        let p = Vec3::new(
            (lcg(&mut seed) - 0.5) * 20.0,
            0.5 + lcg(&mut seed) * 6.0,
            -2.0 - lcg(&mut seed) * 40.0,
        );
        instances.push(tinted(
            cube,
            Mat4::from_scale_rotation_translation(Vec3::splat(0.8), Quat::IDENTITY, p),
            &mut seed,
        ));
    }
    // 20 cubes devant : toujours dessinés.
    for k in 0..20 {
        let p = Vec3::new(-3.0 + (k % 5) as f32 * 1.5, 0.5 + (k / 5) as f32, 4.0);
        instances.push(tinted(
            cube,
            Mat4::from_scale_rotation_translation(Vec3::splat(0.5), Quat::IDENTITY, p),
            &mut seed,
        ));
    }
    let camera = Camera3d::look_at(Vec3::new(0.0, 2.0, 10.0), Vec3::new(0.0, 2.0, 0.0));
    let (with, without, p) = compare(&mut r, &instances, camera);
    eprintln!("{}", p.summary());
    if !p.occlusion {
        eprintln!("GPU sans calcul ni dessin indirect : occlusion non testée");
        return;
    }
    assert!(p.occluders >= 2, "{}", p.summary());
    assert_eq!(p.main_tested, p.main_drawn, "{}", p.summary());
    assert!(p.main_occluded >= 490, "{}", p.summary());
    // Les cubes de devant, le mur et le sol restent dessinés.
    assert!(p.main_tested - p.main_occluded >= 22, "{}", p.summary());
    let changed = different_pixels(&with, &without);
    assert!(changed <= 2, "l'occlusion change {changed} pixels");
}

#[test]
fn street_view_hides_blocks_without_changing_the_image() {
    let Some(mut r) = renderer() else {
        return;
    };
    let cube = r.load_model(&ModelData::cube(1.0, [1.0; 4])).unwrap();
    let ground = r
        .load_model(&ModelData::plane(60.0, [0.35, 0.36, 0.38, 1.0]))
        .unwrap();
    let mut seed = 391u64;
    let mut instances = vec![ModelInstance::new(
        ground,
        Mat4::from_scale(Vec3::new(10.0, 1.0, 10.0)),
    )];
    // Rue le long de l'axe x, bordée d'immeubles continus ; îlots derrière, remplis d'objets.
    for side in [-1.0f32, 1.0] {
        for b in 0..30 {
            let x = -150.0 + b as f32 * 10.0;
            let h = 10.0 + lcg(&mut seed) * 20.0;
            instances.push(tinted(
                cube,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(10.0, h, 10.0),
                    Quat::IDENTITY,
                    Vec3::new(x, h * 0.5, side * 11.0),
                ),
                &mut seed,
            ));
        }
    }
    for _ in 0..2000 {
        let side = if lcg(&mut seed) < 0.5 { -1.0 } else { 1.0 };
        let p = Vec3::new(
            (lcg(&mut seed) - 0.5) * 300.0,
            0.0,
            side * (20.0 + lcg(&mut seed) * 120.0),
        );
        let s = 0.3 + lcg(&mut seed) * 2.0;
        instances.push(tinted(
            cube,
            Mat4::from_scale_rotation_translation(
                Vec3::splat(s),
                Quat::from_rotation_y(lcg(&mut seed) * 6.3),
                p + Vec3::Y * s * 0.5,
            ),
            &mut seed,
        ));
    }
    let camera = Camera3d {
        far: 1000.0,
        ..Camera3d::look_at(Vec3::new(-140.0, 1.7, 0.0), Vec3::new(0.0, 6.0, 0.0))
    };
    let (with, without, p) = compare(&mut r, &instances, camera);
    eprintln!("{}", p.summary());
    if !p.occlusion {
        eprintln!("GPU sans calcul ni dessin indirect : occlusion non testée");
        return;
    }
    // Les objets derrière les façades sont cachés : la grande majorité de ceux testés.
    assert!(p.main_occluded * 10 > p.main_tested * 7, "{}", p.summary());
    let changed = different_pixels(&with, &without);
    assert!(changed <= 4, "l'occlusion change {changed} pixels");
}

#[test]
fn occlusion_pauses_itself_when_it_hides_nothing() {
    let Some(mut r) = renderer() else {
        return;
    };
    let cube = r.load_model(&ModelData::cube(1.0, [1.0; 4])).unwrap();
    let mut seed = 7u64;
    // Cubes épars devant la caméra : rien ne cache rien.
    let instances: Vec<ModelInstance> = (0..200)
        .map(|k| {
            let p = Vec3::new((k % 20) as f32 - 10.0, (k / 20) as f32 * 0.8, -4.0);
            tinted(
                cube,
                Mat4::from_scale_rotation_translation(Vec3::splat(0.3), Quat::IDENTITY, p),
                &mut seed,
            )
        })
        .collect();
    let camera = Camera3d::look_at(Vec3::new(0.0, 4.0, 12.0), Vec3::new(0.0, 3.0, 0.0));
    let mut post = PostSettings::preset(Quality::Low);
    post.lueur.enabled = false;
    let frame = Frame3d {
        post,
        continuous: true,
        ..Frame3d::new(camera, &instances)
    };
    let mut paused = false;
    for _ in 0..8 {
        r.draw_3d(&frame).unwrap();
        r.gpu().wait_idle().unwrap();
        let p = r.renderer_3d().unwrap().profile().clone();
        if p.occlusion_paused {
            // Image suivante : plus de pré-passe ni de tri GPU.
            r.draw_3d(&frame).unwrap();
            let next = r.renderer_3d().unwrap().profile().clone();
            assert!(!next.occlusion && next.occluders == 0, "{}", next.summary());
            paused = true;
            break;
        }
    }
    let p = r.renderer_3d().unwrap().profile().clone();
    if !paused && p.main_tested == 0 && !p.occlusion {
        eprintln!("GPU sans calcul ni dessin indirect : pause non testée");
        return;
    }
    assert!(paused, "{}", p.summary());
}
