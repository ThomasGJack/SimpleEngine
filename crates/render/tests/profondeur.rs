//! Profondeur dessinée d'abord (`Culling::depth_first`, GPU réel) : l'image ne change pas.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_render::{
    Camera3d, Frame3d, HairModel, ImageData, ModelData, ModelInstance, OffscreenRenderer,
    PostSettings, Quality,
};

/// Une texture à moitié percée.
fn pierced() -> ImageData {
    let pixels = (0..64).flat_map(|i| {
        let solid = (i % 8 + i / 8) % 2 == 0;
        [200, 120, 40, if solid { 255 } else { 60 }]
    });
    ImageData::from_rgba(8, 8, pixels.collect()).unwrap()
}

/// Objets opaques l'un derrière l'autre, teinte transparente et texture percée : ce qui laisse
/// voir à travers ne cache rien.
#[test]
fn depth_first_gives_the_same_image() {
    let camera = Camera3d::look_at(Vec3::new(5.0, 2.5, 6.0), Vec3::new(0.0, 0.5, 0.0));
    let cube = ModelData::builtin("@cube").unwrap();
    let mut holes = cube.clone();
    holes.images = vec![pierced()];
    for m in &mut holes.materials {
        m.base_color_texture = Some(0);
    }
    let shots = |quality| {
        let mut renderer = OffscreenRenderer::new(320, 200).unwrap();
        let solid = renderer.load_model(&cube).unwrap();
        let holes = renderer.load_model(&holes).unwrap();
        let object = |model, at: Vec3, scale: Vec3, tint| ModelInstance {
            tint,
            ..ModelInstance::new(
                model,
                Mat4::from_translation(at) * Mat4::from_rotation_y(0.4) * Mat4::from_scale(scale),
            )
        };
        let instances = [
            object(
                solid,
                Vec3::NEG_Y * 0.55,
                Vec3::new(14.0, 0.1, 14.0),
                [0.6, 0.6, 0.6, 1.0],
            ),
            object(
                solid,
                Vec3::new(-1.5, 0.5, -2.0),
                Vec3::splat(2.0),
                [1.0, 0.1, 0.1, 1.0],
            ),
            object(
                solid,
                Vec3::new(0.5, 0.5, 0.5),
                Vec3::ONE,
                [0.1, 0.2, 1.0, 1.0],
            ),
            object(
                solid,
                Vec3::new(2.0, 0.5, 2.0),
                Vec3::ONE,
                [0.1, 1.0, 0.1, 0.4],
            ),
            object(holes, Vec3::new(0.0, 0.5, 2.5), Vec3::ONE, [1.0; 4]),
        ];
        [false, true].map(|depth_first| {
            let mut post = PostSettings::preset(quality);
            post.culling.depth_first = depth_first;
            post.budget.enabled = false;
            let frame = Frame3d {
                post,
                ..Frame3d::new(camera, &instances)
            };
            renderer.render_3d(&frame).unwrap()
        })
    };
    for quality in [Quality::Low, Quality::High] {
        let [before, after] = shots(quality);
        let worst = (before.rgba().iter().zip(after.rgba()))
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(worst <= 2, "{quality:?} : écart de {worst} sur 255");
    }
}

/// Cheveux éclairés une fois par pixel ou directement : même image, derrière un cube compris.
#[test]
fn strands_lit_once_look_the_same() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/characters/tete/tete_ovale.glb"
    );
    let head = ModelData::from_glb_file(path).unwrap().frozen(&[], &[]);
    let style = se_living::strands::Style {
        cut: se_living::strands::Cut::Long,
        length: 0.3,
        curl: 0.0,
        density: 0.6,
        hat: false,
        seed: 3,
    };
    let hair = HairModel::new(&head, &style, 1, true).unwrap();
    let mut renderer = OffscreenRenderer::new(480, 320).unwrap();
    let hair = renderer.load_hair(&hair).unwrap();
    let cube = renderer
        .load_model(&ModelData::builtin("@cube").unwrap())
        .unwrap();
    let (at, size) = (Vec3::new(0.04, 1.66, 0.25), Vec3::new(0.06, 0.5, 0.02));
    let instances = [
        ModelInstance::new(hair, Mat4::IDENTITY),
        ModelInstance::new(cube, Mat4::from_translation(at) * Mat4::from_scale(size)),
    ];
    let camera = Camera3d::look_at(Vec3::new(0.3, 1.7, 0.9), Vec3::new(0.0, 1.62, 0.0));
    let [before, after] = [false, true].map(|depth_first| {
        let mut post = PostSettings::preset(Quality::High);
        post.culling.depth_first = depth_first;
        post.budget.enabled = false;
        let frame = Frame3d {
            post,
            ..Frame3d::new(camera, &instances)
        };
        renderer.render_3d(&frame).unwrap()
    });
    let gaps: Vec<u8> = (before.rgba().iter().zip(after.rgba()))
        .map(|(a, b)| a.abs_diff(*b))
        .collect();
    let mean = gaps.iter().map(|g| f64::from(*g)).sum::<f64>() / gaps.len() as f64;
    let far = gaps.iter().filter(|g| **g > 8).count();
    // Deux mèches au même endroit à un arrondi près peuvent s'échanger.
    assert!(mean < 0.05, "écart moyen de {mean} sur 255");
    assert!(
        far * 500 < gaps.len(),
        "{far} valeurs changent de plus de 8"
    );
}
