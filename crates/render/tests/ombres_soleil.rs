//! Cartes d'ombre du soleil comparées à la géométrie exacte : l'ombre part du pied des objets
//! (pas de jour entre les deux) et une surface éclairée n'a pas de rayures.
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_render::{
    AntiAliasing, Camera3d, DirectionalLight, Frame3d, ModelData, ModelInstance, OffscreenRenderer,
    PostSettings, Quality,
};

const WIDTH: usize = 1280;
const HEIGHT: usize = 720;

fn renderer() -> Option<OffscreenRenderer> {
    match OffscreenRenderer::new(WIDTH as u32, HEIGHT as u32) {
        Ok(r) => Some(r),
        Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {e}");
            None
        }
        Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
    }
}

/// Image avec et sans ombres : part de lumière gardée par chaque pixel (1 : rien de caché).
fn kept(
    r: &mut OffscreenRenderer,
    quality: Quality,
    camera: Camera3d,
    sun: Vec3,
    instances: &[ModelInstance],
) -> Vec<f32> {
    let mut shot = |shadows: bool| {
        let mut post = PostSettings::preset(quality);
        post.exposure.auto = false;
        post.anti_aliasing = AntiAliasing::None;
        post.gi.enabled = false;
        post.lueur.enabled = false;
        post.reflections.enabled = false;
        post.ssao.enabled = false;
        post.ssr.enabled = false;
        post.ray_tracing.enabled = false;
        post.contact_shadows.enabled = false;
        post.vignette.enabled = false;
        post.bloom.enabled = false;
        post.shadows.enabled = shadows;
        let frame = Frame3d {
            post,
            light: DirectionalLight {
                direction: -sun,
                ..DirectionalLight::default()
            },
            ..Frame3d::new(camera, instances)
        };
        let image = r.render_3d(&frame).unwrap();
        if shadows && let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            let name = format!(
                "{quality:?}-{:.0}m-{}.png",
                camera.position.z,
                instances.len()
            );
            std::fs::write(
                std::path::Path::new(&dir).join(name),
                image.to_png().unwrap(),
            )
            .unwrap();
        }
        let (pixels, _) = image.rgba().as_chunks::<4>();
        pixels.iter().map(|p| f32::from(p[1])).collect::<Vec<_>>()
    };
    let (open, shaded) = (shot(false), shot(true));
    open.iter()
        .zip(&shaded)
        .map(|(o, s)| s / o.max(1.0))
        .collect()
}

#[test]
fn shadows_start_at_the_feet_and_leave_no_stripes() {
    let Some(mut r) = renderer() else { return };
    let ground = r
        .load_model(&ModelData::plane(200.0, [0.5, 0.5, 0.5, 1.0]))
        .unwrap();
    let cube = r
        .load_model(&ModelData::cube(1.0, [0.5, 0.5, 0.5, 1.0]))
        .unwrap();
    // Une planche debout, de l'épaisseur d'une jambe.
    let instances = [
        ModelInstance::new(ground, Mat4::IDENTITY),
        ModelInstance::new(
            cube,
            Mat4::from_translation(Vec3::Y) * Mat4::from_scale(Vec3::new(0.15, 2.0, 0.6)),
        ),
    ];
    let mut wrong = Vec::new();
    for quality in [Quality::Low, Quality::Medium, Quality::High] {
        for (distance, elevation) in [(5.0_f32, 25.0_f32), (5.0, 60.0), (18.0, 25.0), (18.0, 60.0)]
        {
            let (sin, cos) = elevation.to_radians().sin_cos();
            // Soleil à gauche : l'ombre part vers la droite de l'image.
            let sun = Vec3::new(-cos, sin, 0.0);
            let camera =
                Camera3d::look_at(Vec3::new(0.0, distance * 0.35, distance), Vec3::Y * 0.3);
            let kept = kept(&mut r, quality, camera, sun, &instances);
            let view = camera.view_projection(WIDTH as f32 / HEIGHT as f32);
            let at = |p: Vec3| {
                let c = view.project_point3(p);
                let x = (c.x * 0.5 + 0.5) * WIDTH as f32;
                let y = (0.5 - c.y * 0.5) * HEIGHT as f32;
                kept[y as usize * WIDTH + x as usize]
            };
            // Longueur de sol encore éclairée entre le pied et son ombre.
            let cast = 2.0 * cos / sin;
            let half = 0.5 + 0.5 * at(Vec3::new(0.075 + cast * 0.6, 0.0, 0.0));
            assert!(half < 0.95, "aucune ombre à {distance} m ({quality:?})");
            let gap = (1..200)
                .map(|k| k as f32 * 0.01)
                .find(|d| at(Vec3::new(0.075 + d, 0.0, 0.0)) < half)
                .unwrap_or(2.0);
            // Sol éclairé, loin de l'ombre : tout doit rester clair.
            let stripes = (0..HEIGHT)
                .flat_map(|y| (0..WIDTH / 2 - 60).map(move |x| (x, y)))
                .filter(|(x, y)| kept[y * WIDTH + x] < 0.97)
                .count();
            println!(
                "{quality:?}, {distance} m, soleil à {elevation}° : jour de {:.0} cm, {stripes} pixels rayés",
                gap * 100.0
            );
            if gap > 0.12 || stripes > 0 {
                wrong.push(format!("{quality:?} {distance} m {elevation}°"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// Le rayon parti de `p` vers le soleil traverse-t-il la boîte, agrandie de `margin` ?
fn hits(p: Vec3, sun: Vec3, (min, max): (Vec3, Vec3), margin: f32) -> bool {
    let (a, b) = ((min - margin - p) / sun, (max + margin - p) / sun);
    let (enter, leave) = (a.min(b).max_element(), a.max(b).min_element());
    leave > enter.max(0.0)
}

#[test]
fn a_parked_car_and_slopes_are_shaded_evenly() {
    let Some(mut r) = renderer() else { return };
    let ground = r
        .load_model(&ModelData::plane(200.0, [0.5, 0.5, 0.5, 1.0]))
        .unwrap();
    let cube = r
        .load_model(&ModelData::cube(1.0, [0.5, 0.5, 0.5, 1.0]))
        .unwrap();
    let ball = r
        .load_model(&ModelData::sphere(1.0, [0.5, 0.5, 0.5, 1.0]))
        .unwrap();
    let boxed = |min: Vec3, max: Vec3| {
        let place = Mat4::from_translation((min + max) / 2.0) * Mat4::from_scale(max - min);
        ModelInstance::new(cube, place)
    };
    // Caisse à 25 cm du sol, cabine et roues.
    let mut car = vec![
        (Vec3::new(-2.0, 0.25, -0.9), Vec3::new(2.0, 0.8, 0.9)),
        (Vec3::new(-1.0, 0.8, -0.8), Vec3::new(1.0, 1.4, 0.8)),
    ];
    for x in [-1.3, 1.3] {
        for z in [-0.85, 0.85] {
            car.push((
                Vec3::new(x - 0.3, 0.0, z - 0.1),
                Vec3::new(x + 0.3, 0.6, z + 0.1),
            ));
        }
    }
    let mut instances = vec![ModelInstance::new(ground, Mat4::IDENTITY)];
    instances.extend(car.iter().map(|&(min, max)| boxed(min, max)));
    // Pentes de plus en plus raides, et une boule.
    for (k, tilt) in [15.0_f32, 35.0, 55.0, 75.0].into_iter().enumerate() {
        let place = Mat4::from_translation(Vec3::new(-6.0 + 4.0 * k as f32, 0.5, -5.0))
            * Mat4::from_rotation_z(tilt.to_radians())
            * Mat4::from_scale(Vec3::new(2.0, 0.1, 2.0));
        instances.push(ModelInstance::new(cube, place));
    }
    instances.push(ModelInstance::new(
        ball,
        Mat4::from_translation(Vec3::new(-4.0, 0.5, 0.0)),
    ));
    let mut wrong = Vec::new();
    for quality in [Quality::Low, Quality::Medium, Quality::High] {
        for distance in [6.0_f32, 14.0] {
            let sun = Vec3::new(-0.5, 0.6, 0.35).normalize();
            let camera = Camera3d::look_at(Vec3::new(0.0, distance * 0.3, distance), Vec3::Y * 0.3);
            let kept = kept(&mut r, quality, camera, sun, &instances);
            let view = camera
                .view_projection(WIDTH as f32 / HEIGHT as f32)
                .inverse();
            let (mut inside, mut leaks) = (0, 0);
            for y in 0..HEIGHT {
                for x in 0..WIDTH {
                    let ndc = |z| {
                        view.project_point3(Vec3::new(
                            (x as f32 + 0.5) / WIDTH as f32 * 2.0 - 1.0,
                            1.0 - (y as f32 + 0.5) / HEIGHT as f32 * 2.0,
                            z,
                        ))
                    };
                    let (from, to) = (ndc(0.0), ndc(0.5));
                    let dir = (to - from).normalize();
                    if dir.y >= 0.0 {
                        continue;
                    }
                    // Sol vu, franchement à l'ombre de la voiture.
                    let p = from - dir * (from.y / dir.y);
                    let seen = !car.iter().any(|&b| hits(p, -dir, b, 0.03));
                    if seen && car.iter().any(|&b| hits(p, sun, b, -0.12)) {
                        inside += 1;
                        leaks += usize::from(kept[y * WIDTH + x] > 0.85);
                    }
                }
            }
            println!("{quality:?}, {distance} m : {leaks} pixels éclairés sur {inside} à l'ombre");
            assert!(inside > 1000);
            if leaks > 0 {
                wrong.push(format!("{quality:?} {distance} m : {leaks}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}
