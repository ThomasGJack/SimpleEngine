//! Phase 113 — quand l'origine de l'image se déplace, rien ne se voit : ombres, éclairage
//! indirect, anticrénelage temporel, herbe et nuages continuent là où ils en étaient.
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use glam::{DVec3, Mat4, Vec3};
use se_render::{
    AntiAliasing, Camera3d, Frame3d, GrassPatch, ImageData, ModelData, ModelInstance,
    OffscreenRenderer, PointLight, PostSettings, Quality, Sky,
};

const IMAGES: usize = 10;

/// Rend [`IMAGES`] images à la suite d'une scène placée à 100 km du centre et renvoie la
/// dernière. `origins` : origine de l'image pour chaque image.
fn run(origins: impl Fn(usize) -> DVec3) -> Option<ImageData> {
    let mut r = match OffscreenRenderer::new(240, 135) {
        Ok(r) => r,
        Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {e}");
            return None;
        }
        Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
    };
    let center = DVec3::new(100_352.0, 0.0, -100_352.0);
    let cube = r.load_model(&ModelData::cube(1.0, [0.8; 4])).unwrap();
    let ground = r
        .load_model(&ModelData::plane(60.0, [0.4, 0.4, 0.42, 1.0]))
        .unwrap();
    let mut post = PostSettings::preset(Quality::Medium);
    post.exposure.auto = false;
    post.anti_aliasing = AntiAliasing::Taa;
    post.shadows.point_shadows = true;
    let mut image = None;
    for i in 0..IMAGES {
        let origin = origins(i);
        let at = |x: f64, y: f64, z: f64| (center + DVec3::new(x, y, z) - origin).as_vec3();
        let mut instances = vec![ModelInstance::new(
            ground,
            Mat4::from_translation(at(0.0, 0.0, 0.0)),
        )];
        for k in 0..12 {
            let (x, z) = (f64::from(k % 4) * 4.0 - 6.0, f64::from(k / 4) * 4.0 - 4.0);
            instances.push(ModelInstance::new(
                cube,
                Mat4::from_translation(at(x, 0.5, z))
                    * Mat4::from_scale(Vec3::new(1.0, 1.0 + (k % 3) as f32, 1.0)),
            ));
        }
        let lights = [PointLight {
            position: at(-2.0, 2.5, 2.0),
            range: 10.0,
            ..PointLight::default()
        }];
        let grass = [GrassPatch {
            center: at(4.0, 0.0, 6.0),
            area: glam::Vec2::splat(6.0),
            density: 40.0,
            height: 0.4,
            radius: 30.0,
            color: Vec3::new(0.2, 0.45, 0.12),
            ground: None,
        }];
        let frame = Frame3d {
            post: post.clone(),
            continuous: true,
            origin,
            point_lights: &lights,
            grass: &grass,
            sky: Some(Sky::default()),
            time: i as f32 / 30.0,
            ..Frame3d::new(
                Camera3d::look_at(at(0.0, 7.0, 16.0), at(0.0, 0.0, 0.0)),
                &instances,
            )
        };
        image = Some(r.render_3d(&frame).unwrap());
    }
    image
}

fn different_pixels(a: &ImageData, b: &ImageData, levels: u8) -> usize {
    a.rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba().as_chunks::<4>().0)
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > levels))
        .count()
}

#[test]
fn moving_the_origin_does_not_change_the_image() {
    let near = DVec3::new(100_352.0, 0.0, -100_352.0);
    let step = DVec3::new(1024.0, 0.0, -1024.0);
    let Some(kept) = run(|_| near) else {
        return;
    };
    // L'origine change à l'avant-dernière image : la suivante repose sur l'historique décalé.
    let moved = run(|i| if i < IMAGES - 2 { near - step } else { near }).unwrap();
    let changed = different_pixels(&kept, &moved, 6);
    // Restent quelques brins d'herbe et étoiles plus fins qu'un pixel, sensibles au dernier
    // chiffre d'un nombre à 32 bits.
    println!("{changed} pixels différents sur 32 400");
    assert!(changed < 200, "{changed} pixels différents");
}
