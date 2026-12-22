//! Phase 71 — validation de Myriade (des milliers de lumières ombrées), sur un vrai GPU
//! (lavapipe en CI) :
//!
//! - plus de limite de 16 lumières : 64 lampes éclairent toutes le sol ;
//! - une lumière sans cubemap d'ombre est ombrée par lancer de rayons (champ de Lueur), en
//!   mode déterministe (sans TAA) comme en tirage au sort débruité par le TAA ;
//! - une ville de nuit avec 1000 lumières ombrées se rend (grappes bornées, état publié).
//!
//! Captures : `SE_SHOT_DIR=dossier cargo test --release -p se_render --test myriade -- --nocapture`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::time::Instant;

use glam::{Mat4, Quat, Vec3};
use se_render::{
    AntiAliasing, Camera3d, DirectionalLight, Frame3d, ImageData, ModelData, ModelId,
    ModelInstance, OffscreenRenderer, PointLight, PostSettings, Quality,
};

const W: u32 = 192;
const H: u32 = 192;

fn save(name: &str, image: &ImageData) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        let path = PathBuf::from(dir).join(format!("{name}.png"));
        let buffer =
            image::RgbaImage::from_raw(image.width(), image.height(), image.rgba().to_vec())
                .unwrap();
        buffer.save(path).unwrap();
    }
}

fn setup() -> (OffscreenRenderer, ModelId) {
    let mut renderer = OffscreenRenderer::new(W, H).expect("GPU (lavapipe en CI)");
    let cube = renderer
        .load_model(&ModelData::cube(1.0, [1.0, 1.0, 1.0, 1.0]))
        .unwrap();
    (renderer, cube)
}

fn block(cube: ModelId, center: Vec3, size: Vec3, tint: [f32; 4]) -> ModelInstance {
    ModelInstance {
        tint,
        ..ModelInstance::new(
            cube,
            Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, center),
        )
    }
}

/// Vue de dessus (presque) d'un sol de `half` mètres de demi-côté.
fn top_camera(height: f32) -> Camera3d {
    Camera3d {
        fov_y: 60f32.to_radians(),
        far: 200.0,
        ..Camera3d::look_at(Vec3::new(0.0, height, 0.01), Vec3::ZERO)
    }
}

/// Nuit noire : ni soleil ni ambiante.
fn night() -> DirectionalLight {
    DirectionalLight {
        intensity: 0.0,
        ambient: Vec3::ZERO,
        shadows: false,
        ..DirectionalLight::default()
    }
}

fn settings() -> PostSettings {
    let mut s = PostSettings::preset(Quality::Medium);
    s.exposure.auto = false;
    s.bloom.enabled = false;
    s.vignette.enabled = false;
    s.ssao.enabled = false;
    s.contact_shadows.enabled = false;
    s.reflections.enabled = false;
    s
}

/// Luminance moyenne (0..1) autour du point monde `p` (carré de `r` pixels).
fn lum_at(image: &ImageData, camera: &Camera3d, p: Vec3, r: i32) -> f32 {
    let clip = camera.view_projection(W as f32 / H as f32) * p.extend(1.0);
    let ndc = clip.truncate() / clip.w;
    let cx = ((ndc.x * 0.5 + 0.5) * W as f32) as i32;
    let cy = ((0.5 - ndc.y * 0.5) * H as f32) as i32;
    let mut sum = 0.0;
    let mut n: f32 = 0.0;
    for y in (cy - r).max(0)..(cy + r + 1).min(H as i32) {
        for x in (cx - r).max(0)..(cx + r + 1).min(W as i32) {
            let i = ((y as u32 * W + x as u32) * 4) as usize;
            let px = &image.rgba()[i..i + 3];
            sum +=
                0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2]);
            n += 1.0;
        }
    }
    sum / n.max(1.0) / 255.0
}

#[test]
fn sixty_four_lights_all_light_the_floor() {
    let (mut renderer, cube) = setup();
    let instances = vec![block(
        cube,
        Vec3::new(0.0, -0.1, 0.0),
        Vec3::new(60.0, 0.2, 60.0),
        [0.8, 0.8, 0.8, 1.0],
    )];
    let lights: Vec<PointLight> = (0..64)
        .map(|i| PointLight {
            position: Vec3::new(
                (i % 8) as f32 * 5.0 - 17.5,
                1.0,
                (i / 8) as f32 * 5.0 - 17.5,
            ),
            color: Vec3::ONE,
            intensity: 3.0,
            range: 2.5,
            shadows: false,
            ..PointLight::default()
        })
        .collect();
    let camera = top_camera(36.0);
    let mut lit = Vec::new();
    for myriade in [false, true] {
        let mut post = settings();
        post.myriade.enabled = myriade;
        let image = renderer
            .render_3d(&Frame3d {
                light: night(),
                post,
                clear_color: [0.0, 0.0, 0.0, 1.0],
                point_lights: &lights,
                ..Frame3d::new(camera, &instances)
            })
            .unwrap();
        save(
            if myriade {
                "myriade_64"
            } else {
                "myriade_64_avant"
            },
            &image,
        );
        let count = lights
            .iter()
            .filter(|l| lum_at(&image, &camera, l.position.with_y(0.0), 1) > 0.05)
            .count();
        let stats = renderer.renderer_3d().unwrap().myriade_stats().clone();
        println!("Myriade {myriade} : {count} lampes visibles au sol, {stats:?}");
        if myriade {
            assert_eq!((stats.lights, stats.clustered), (64, 64), "{stats:?}");
            assert_eq!(stats.visible, 64, "{stats:?}");
        }
        lit.push(count);
    }
    assert!(lit[0] <= 16, "sans Myriade : {} lampes", lit[0]);
    assert_eq!(lit[1], 64, "avec Myriade : {} lampes", lit[1]);
}

/// Une lampe au centre, un mur à l'est : le sol derrière le mur doit être à l'ombre.
/// Renvoie (derrière le mur, côté ouest libre).
fn wall_scene(
    renderer: &mut OffscreenRenderer,
    cube: ModelId,
    post: PostSettings,
    frames: u32,
    name: &str,
) -> (f32, f32) {
    let instances = vec![
        block(
            cube,
            Vec3::new(0.0, -0.1, 0.0),
            Vec3::new(30.0, 0.2, 30.0),
            [0.8, 0.8, 0.8, 1.0],
        ),
        // Mur épais (1 m) et lampes à 2,5 m : le sol est dans le volume grossier du champ de
        // Lueur (voxels de 1 m, caméra haute), où un obstacle plus fin qu'un voxel ou à moins
        // d'un voxel du sol ne fait plus d'ombre par rayon.
        block(
            cube,
            Vec3::new(1.5, 1.5, 0.0),
            Vec3::new(1.0, 3.0, 8.0),
            [0.7, 0.7, 0.7, 1.0],
        ),
    ];
    // Plusieurs lumières ombrées par rayon, toutes du même côté du mur (deux sont proches
    // l'une de l'autre pour que le tirage au sort ait du choix).
    let lights = [
        PointLight {
            position: Vec3::new(0.0, 2.5, 0.0),
            color: Vec3::ONE,
            intensity: 12.0,
            range: 9.0,
            shadows: true,
            ..PointLight::default()
        },
        PointLight {
            position: Vec3::new(-0.3, 2.3, 0.8),
            color: Vec3::new(1.0, 0.6, 0.3),
            intensity: 6.0,
            range: 9.0,
            shadows: true,
            ..PointLight::default()
        },
    ];
    // Caméra assez basse : le champ de Lueur (qui porte les rayons) suit la caméra.
    let camera = Camera3d {
        fov_y: 60f32.to_radians(),
        ..Camera3d::look_at(Vec3::new(0.0, 7.0, 3.0), Vec3::new(0.0, 0.0, 0.0))
    };
    let mut image = None;
    for i in 0..frames {
        image = Some(
            renderer
                .render_3d(&Frame3d {
                    light: night(),
                    post: post.clone(),
                    clear_color: [0.0, 0.0, 0.0, 1.0],
                    point_lights: &lights,
                    continuous: frames > 1,
                    dt: 1.0 / 60.0,
                    time: i as f32 / 60.0,
                    ..Frame3d::new(camera, &instances)
                })
                .unwrap(),
        );
    }
    let image = image.unwrap();
    save(name, &image);
    let behind = lum_at(&image, &camera, Vec3::new(4.0, 0.0, 0.0), 3);
    let open = lum_at(&image, &camera, Vec3::new(-3.5, 0.0, 0.0), 3);
    (behind, open)
}

#[test]
fn ray_traced_shadows_without_shadow_maps() {
    let (mut renderer, cube) = setup();
    let mut post = settings();
    // Pas de cubemap : toutes les ombres passent par les rayons de Myriade.
    post.shadows.point_shadows = false;
    // Lueur garde son champ (les rayons en ont besoin) mais sans lumière rebondie.
    post.lueur.intensity = 0.0;
    post.myriade.shadow_rays = 0;
    let (behind0, open0) = wall_scene(
        &mut renderer,
        cube,
        post.clone(),
        1,
        "myriade_mur_sans_rayons",
    );
    post.myriade.shadow_rays = 2;
    let (behind, open) = wall_scene(&mut renderer, cube, post.clone(), 1, "myriade_mur_rayons");
    let stats = renderer.renderer_3d().unwrap().myriade_stats().clone();
    println!(
        "sans rayons : {behind0:.3} / {open0:.3} ; avec : {behind:.3} / {open:.3} ; {stats:?}"
    );
    assert!(
        stats.ray_field && stats.ray_shadowed == 2 && stats.shadow_rays == 2,
        "{stats:?}"
    );
    assert!(!stats.stochastic);
    assert!(
        open0 > 0.1 && behind0 > open0 * 0.6,
        "sans rayons, le mur ne cache rien : {behind0} / {open0}"
    );
    // Valeurs sRGB : 0,45 en sRGB ≈ 0,15 en linéaire.
    assert!(
        behind < open * 0.5 && behind < behind0 * 0.6,
        "derrière le mur : {behind} contre {open}"
    );

    assert!(stats.half_res, "{stats:?}");
    // Rayons en pleine résolution : même ombre.
    post.myriade.half_res = false;
    let (behind_f, open_f) = wall_scene(
        &mut renderer,
        cube,
        post.clone(),
        1,
        "myriade_mur_pleine_res",
    );
    println!("pleine résolution : {behind_f:.3} / {open_f:.3}");
    assert!(
        (behind_f - behind).abs() < 0.03,
        "{behind_f} contre {behind}"
    );

    // Tirage au sort + TAA (débruitage temporel) : même ombre après quelques images.
    post.anti_aliasing = AntiAliasing::Taa;
    post.myriade.stochastic = true;
    post.myriade.shadow_rays = 1;
    let (behind_s, open_s) = wall_scene(&mut renderer, cube, post, 12, "myriade_mur_stochastique");
    let stats = renderer.renderer_3d().unwrap().myriade_stats().clone();
    println!("tirage au sort : {behind_s:.3} / {open_s:.3}");
    assert!(stats.stochastic, "{stats:?}");
    assert!(
        behind_s < open_s * 0.55 && behind_s < behind0 * 0.6,
        "derrière le mur : {behind_s} contre {open_s}"
    );
}

#[test]
fn night_city_with_thousand_shadowed_lights() {
    let (mut renderer, cube) = setup();
    let mut instances = vec![block(
        cube,
        Vec3::new(0.0, -0.1, 0.0),
        Vec3::new(120.0, 0.2, 120.0),
        [0.35, 0.35, 0.37, 1.0],
    )];
    for i in 0..36 {
        let (bx, bz) = ((i % 6) as f32, (i / 6) as f32);
        let h = 6.0 + (i * 7 % 11) as f32;
        instances.push(block(
            cube,
            Vec3::new(-50.0 + bx * 20.0, h * 0.5, -50.0 + bz * 20.0),
            Vec3::new(12.0, h, 12.0),
            [0.6, 0.58, 0.55, 1.0],
        ));
    }
    let lights: Vec<PointLight> = (0..1000)
        .map(|i| {
            let x = (i % 40) as f32 * 3.0 - 58.5;
            let z = (i / 40) as f32 * 4.8 - 58.0;
            PointLight {
                position: Vec3::new(x, 0.8 + (i % 3) as f32 * 2.0, z),
                color: [
                    Vec3::new(1.0, 0.7, 0.4),
                    Vec3::new(0.3, 0.6, 1.0),
                    Vec3::new(1.0, 0.3, 0.5),
                ][i % 3],
                intensity: 5.0,
                range: 5.0,
                shadows: true,
                ..PointLight::default()
            }
        })
        .collect();
    let camera = Camera3d {
        fov_y: 65f32.to_radians(),
        far: 300.0,
        ..Camera3d::look_at(Vec3::new(0.0, 8.0, 40.0), Vec3::new(0.0, 0.0, -10.0))
    };
    let start = Instant::now();
    let image = renderer
        .render_3d(&Frame3d {
            light: night(),
            post: settings(),
            clear_color: [0.01, 0.01, 0.03, 1.0],
            point_lights: &lights,
            ..Frame3d::new(camera, &instances)
        })
        .unwrap();
    let elapsed = start.elapsed();
    save("myriade_ville_1000", &image);
    let stats = renderer.renderer_3d().unwrap().myriade_stats().clone();
    println!("ville : {elapsed:?} (lavapipe, capture isolée), {stats:?}");
    assert!(stats.active && stats.lights == 1000, "{stats:?}");
    assert_eq!(stats.shadow_mapped, 8);
    assert_eq!(stats.ray_shadowed, 992);
    assert!(stats.visible > 300, "{stats:?}");
    assert!(stats.max_per_cluster <= se_render::MAX_LIGHTS_PER_CLUSTER);
    let mean: f32 =
        image.rgba().chunks(4).map(|p| f32::from(p[1])).sum::<f32>() / (W * H) as f32 / 255.0;
    assert!(mean > 0.03, "ville trop sombre : {mean}");
}
