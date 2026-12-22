//! Validation phase 105 : une capture ne dépend que de la scène.
//!
//! Deux captures de la même scène sont identiques à l'octet près, quoi qu'on ait rendu entre
//! les deux (autre vue, images continues), et l'occlusion Hi-Z ne change aucun pixel.
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
//! `SE_SHOT_DIR` : dossier où écrire les images qui diffèrent.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Quat, Vec3};
use se_render::{
    Camera3d, Frame3d, ImageData, MaterialOverride, ModelData, ModelInstance, OffscreenRenderer,
    PointLight, PostSettings, Quality,
};

const W: u32 = 480;
const H: u32 = 270;

fn renderer() -> Option<OffscreenRenderer> {
    match OffscreenRenderer::new(W, H) {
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

/// Pixels différents (au moindre écart) et plus grand écart d'un canal.
fn difference(a: &ImageData, b: &ImageData) -> (usize, u8) {
    let mut count = 0;
    let mut worst = 0;
    for (p, q) in a
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba().as_chunks::<4>().0)
    {
        let d = p.iter().zip(q).map(|(x, y)| x.abs_diff(*y)).max().unwrap();
        count += usize::from(d > 0);
        worst = worst.max(d);
    }
    (count, worst)
}

fn assert_same(label: &str, a: &ImageData, b: &ImageData) {
    let (count, worst) = difference(a, b);
    eprintln!("{label} : {count} px différents, écart maximal {worst}");
    if count > 0
        && let Ok(dir) = std::env::var("SE_SHOT_DIR")
    {
        std::fs::create_dir_all(&dir).unwrap();
        for (image, side) in [(a, "a"), (b, "b")] {
            let file = format!("{}_{side}.png", label.replace([' ', '/'], "_"));
            std::fs::write(
                std::path::Path::new(&dir).join(file),
                image.to_png().unwrap(),
            )
            .unwrap();
        }
    }
    assert_eq!(
        count, 0,
        "{label} : {count} px différents, écart maximal {worst}"
    );
}

struct Scene {
    instances: Vec<ModelInstance>,
    lights: Vec<PointLight>,
}

/// Rue bordée de façades alignées. Beaucoup de cubes se touchent ou se traversent avec des
/// faces dans le même plan et des couleurs différentes : l'ordre de dessin s'y voit.
fn street(r: &mut OffscreenRenderer, ground_first: bool) -> Scene {
    let cube = ModelData::cube(1.0, [1.0; 4]);
    let ground = ModelData::plane(120.0, [0.4, 0.4, 0.42, 1.0]);
    let (cube, ground) = if ground_first {
        let ground = r.load_model(&ground).unwrap();
        (r.load_model(&cube).unwrap(), ground)
    } else {
        let cube = r.load_model(&cube).unwrap();
        (cube, r.load_model(&ground).unwrap())
    };
    let mut seed = 105u64;
    let mut instances = vec![ModelInstance::new(ground, Mat4::IDENTITY)];
    let mut push = |scale: Vec3, rotation: Quat, position: Vec3, seed: &mut u64| {
        let mut i = ModelInstance::new(
            cube,
            Mat4::from_scale_rotation_translation(scale, rotation, position),
        );
        i.material = Some(MaterialOverride {
            base_color: [lcg(seed), lcg(seed), lcg(seed), 1.0],
            roughness: 0.2 + 0.7 * lcg(seed),
            ..MaterialOverride::default()
        });
        instances.push(i);
    };
    for side in [-1.0f32, 1.0] {
        for b in 0..14 {
            let h = 5.0 + lcg(&mut seed) * 12.0;
            // Largeur supérieure au pas : deux façades voisines se recouvrent dans un plan.
            push(
                Vec3::new(7.0, h, 6.0),
                Quat::IDENTITY,
                Vec3::new(-40.0 + b as f32 * 6.0, h * 0.5, side * 9.0),
                &mut seed,
            );
        }
    }
    for k in 0..600 {
        let side = if k % 2 == 0 { -1.0 } else { 1.0 };
        let depth = if k % 3 == 0 { 3.0 } else { 14.0 };
        let s = 0.3 + lcg(&mut seed) * 1.5;
        push(
            Vec3::splat(s),
            Quat::from_rotation_y(lcg(&mut seed) * 6.3),
            Vec3::new(
                (lcg(&mut seed) - 0.5) * 80.0,
                s * 0.5,
                side * (depth + lcg(&mut seed) * depth),
            ),
            &mut seed,
        );
    }
    // Barre d'immeubles à l'horizon, plus large que la moitié de l'écran : l'occlusion la
    // teste avec le dernier niveau de la pyramide de profondeur.
    push(
        Vec3::new(4.0, 40.0, 300.0),
        Quat::IDENTITY,
        Vec3::new(150.0, 20.0, 0.0),
        &mut seed,
    );
    let lights = (0..6)
        .map(|i| PointLight {
            position: Vec3::new(-30.0 + i as f32 * 10.0, 3.0, 0.0),
            range: 9.0,
            ..PointLight::default()
        })
        .collect();
    Scene { instances, lights }
}

fn views() -> [Camera3d; 2] {
    [
        Camera3d {
            far: 300.0,
            ..Camera3d::look_at(Vec3::new(-38.0, 1.7, 0.5), Vec3::new(0.0, 2.5, 0.0))
        },
        Camera3d {
            far: 300.0,
            ..Camera3d::look_at(Vec3::new(30.0, 14.0, 24.0), Vec3::new(0.0, 0.0, 0.0))
        },
    ]
}

fn frame<'a>(s: &'a Scene, post: &PostSettings, camera: Camera3d, continuous: bool) -> Frame3d<'a> {
    Frame3d {
        post: post.clone(),
        continuous,
        dt: if continuous { 1.0 / 60.0 } else { 0.0 },
        point_lights: &s.lights,
        ..Frame3d::new(camera, &s.instances)
    }
}

const PRESETS: [(&str, Quality); 4] = [
    ("bas", Quality::Low),
    ("moyen", Quality::Medium),
    ("haut", Quality::High),
    ("ultra", Quality::Ultra),
];

/// Même scène capturée tout de suite, après un autre point de vue, puis après des images
/// continues d'une autre vue : même image au bit près.
#[test]
fn captures_do_not_depend_on_what_was_drawn_before() {
    for (name, quality) in PRESETS {
        let Some(mut r) = renderer() else {
            return;
        };
        let s = street(&mut r, false);
        let post = PostSettings::preset(quality);
        let [here, there] = views();
        let first = r.render_3d(&frame(&s, &post, here, false)).unwrap();
        let again = r.render_3d(&frame(&s, &post, here, false)).unwrap();
        assert_same(&format!("{name} deux de suite"), &first, &again);
        r.render_3d(&frame(&s, &post, there, false)).unwrap();
        let back = r.render_3d(&frame(&s, &post, here, false)).unwrap();
        assert_same(&format!("{name} apres une autre vue"), &first, &back);
        for _ in 0..6 {
            r.render_3d(&frame(&s, &post, there, true)).unwrap();
        }
        let after = r.render_3d(&frame(&s, &post, here, false)).unwrap();
        assert_same(
            &format!("{name} apres des images continues"),
            &first,
            &after,
        );
    }
}

/// L'occlusion ne cache que des objets invisibles : même image au bit près sans elle.
#[test]
fn occlusion_changes_no_pixel() {
    for (name, quality) in PRESETS {
        let Some(mut r) = renderer() else {
            return;
        };
        let s = street(&mut r, false);
        let mut post = PostSettings::preset(quality);
        for (k, camera) in views().into_iter().enumerate() {
            post.culling.occlusion = true;
            let with = r.render_3d(&frame(&s, &post, camera, false)).unwrap();
            let p = r.renderer_3d().unwrap().profile().clone();
            if !p.occlusion {
                eprintln!("GPU sans calcul ni dessin indirect : occlusion non testée");
                return;
            }
            post.culling.occlusion = false;
            let without = r.render_3d(&frame(&s, &post, camera, false)).unwrap();
            assert_same(&format!("{name} occlusion vue {k}"), &with, &without);
        }
    }
}

/// Un rendu recréé recharge les modèles dans un autre ordre : même image au bit près.
#[test]
fn model_loading_order_changes_no_pixel() {
    let post = PostSettings::preset(Quality::High);
    let mut images = Vec::new();
    for ground_first in [false, true] {
        let Some(mut r) = renderer() else {
            return;
        };
        let s = street(&mut r, ground_first);
        let [here, _] = views();
        images.push(r.render_3d(&frame(&s, &post, here, false)).unwrap());
    }
    assert_same("ordre de chargement", &images[0], &images[1]);
}
