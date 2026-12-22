//! Profondeur dessinée d'abord (`Culling::depth_first`, GPU réel) : l'image ne change pas.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_render::{
    Camera3d, Frame3d, ImageData, ModelData, ModelInstance, OffscreenRenderer, PostSettings,
    Quality,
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
