//! Profondeur dessinée d'abord (`Culling::depth_first`, GPU réel) : l'image ne change pas.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_render::{
    Camera3d, Frame3d, HairModel, ImageData, ModelData, ModelInstance, MorphTarget,
    OffscreenRenderer, PostSettings, Quality,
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

/// Un objet effacé par l'alpha de sa teinte montre ce qui est derrière lui, pas le fond de l'image.
#[test]
fn a_faded_object_shows_what_is_behind() {
    let mut renderer = OffscreenRenderer::new(160, 100).unwrap();
    let cube = (renderer.load_model(&ModelData::builtin("@cube").unwrap())).unwrap();
    let camera = Camera3d::look_at(Vec3::Z * 6.0, Vec3::ZERO);
    let red = ModelInstance {
        tint: [1.0, 0.02, 0.02, 1.0],
        ..ModelInstance::new(
            cube,
            Mat4::from_translation(Vec3::NEG_Z) * Mat4::from_scale(Vec3::new(20.0, 20.0, 0.1)),
        )
    };
    let mut middle = |alpha: f32| {
        let faded = ModelInstance {
            tint: [0.02, 0.02, 1.0, alpha],
            ..ModelInstance::new(cube, Mat4::from_scale(Vec3::splat(2.0)))
        };
        let instances = [red, faded];
        let mut frame = Frame3d {
            post: PostSettings::preset(Quality::Low),
            clear_color: [0.0, 1.0, 0.0, 1.0],
            ..Frame3d::new(camera, &instances)
        };
        frame.post.exposure.auto = false;
        renderer.render_3d(&frame).unwrap().pixel(80, 50).unwrap()
    };
    let [gone, half, solid] = [0.0, 0.5, 1.0].map(&mut middle);
    println!("effacé {gone:?}, à moitié {half:?}, plein {solid:?}");
    assert!(gone[0] > 100 && gone[1] < 60 && gone[2] < 60);
    assert!(half[0] > 60 && half[1] < 90 && half[2] > 60);
    assert!(solid[0] < 90 && solid[2] > 100);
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

/// Peau proche dessinée une fois, surface et lumière à étaler ensemble, ou redessinée pour cette
/// lumière : même image.
#[test]
fn close_skin_drawn_once_looks_the_same() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/characters/tete/tete_ovale.glb"
    );
    let head = ModelData::from_glb_file(path).unwrap();
    let mut renderer = OffscreenRenderer::new(480, 320).unwrap();
    let head = renderer.load_model(&head).unwrap();
    let instances = [ModelInstance::new(head, Mat4::IDENTITY)];
    let camera = Camera3d::look_at(Vec3::new(0.1, 1.66, 0.45), Vec3::new(0.0, 1.64, 0.0));
    let [twice, once] = [false, true].map(|depth_first| {
        let mut post = PostSettings::preset(Quality::High);
        post.culling.depth_first = depth_first;
        post.budget.enabled = false;
        let frame = Frame3d {
            post,
            ..Frame3d::new(camera, &instances)
        };
        renderer.render_3d(&frame).unwrap()
    });
    let far = (twice.rgba().iter().zip(once.rgba()))
        .filter(|(a, b)| a.abs_diff(**b) > 4)
        .count();
    assert!(far < 60, "{far} valeurs changent de plus de 4");
}

/// L'ombre d'un maillage déformé est celle de sa forme, pas celle de sa forme de départ.
#[test]
fn a_blend_shape_casts_its_own_shadow() {
    let cube = ModelData::builtin("@cube").unwrap();
    let mut shaped = cube.clone();
    for mesh in &mut shaped.meshes {
        let count = mesh.vertices.len();
        mesh.morph_targets.push(MorphTarget {
            name: "pousse".to_owned(),
            positions: vec![[1.5, 0.0, 0.0]; count],
            normals: vec![[0.0; 3]; count],
        });
    }
    let mut renderer = OffscreenRenderer::new(320, 200).unwrap();
    let plain = renderer.load_model(&cube).unwrap();
    let shaped = renderer.load_model(&shaped).unwrap();
    let floor = ModelInstance::new(
        plain,
        Mat4::from_translation(Vec3::NEG_Y * 0.55) * Mat4::from_scale(Vec3::new(14.0, 0.1, 14.0)),
    );
    let moved = ModelInstance::new(plain, Mat4::from_translation(Vec3::X * 1.5));
    let grown = ModelInstance {
        morph_weights: Some([0, 1]),
        ..ModelInstance::new(shaped, Mat4::IDENTITY)
    };
    let camera = Camera3d::look_at(Vec3::new(4.0, 5.0, 6.0), Vec3::ZERO);
    let [expected, seen] = [moved, grown].map(|object| {
        let instances = [floor, object];
        // Préréglage bas : l'éclairage suit les cartes d'ombre seules.
        let frame = Frame3d {
            post: PostSettings::preset(Quality::Low),
            morph_weights: &[1.0],
            ..Frame3d::new(camera, &instances)
        };
        renderer.render_3d(&frame).unwrap()
    });
    let wrong = (expected.rgba().iter().zip(seen.rgba()))
        .filter(|(a, b)| a.abs_diff(**b) > 6)
        .count();
    assert!(wrong < 200, "{wrong} valeurs sur {}", expected.rgba().len());
}
