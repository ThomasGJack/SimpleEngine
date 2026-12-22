//! Un `.glb` de Blender aux textures compressées garde son aspect, avec toutes ses cartes.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_assetpipe::{TextureMode, TextureTarget, glb::compress_glb};
use se_render::{Camera3d, Frame3d, ImageData, ModelData, ModelInstance, OffscreenRenderer};

const CAR: &[u8] = include_bytes!("../../render/tests/matieres/voiture.glb");

fn shot(renderer: &mut OffscreenRenderer, glb: &[u8]) -> ImageData {
    let id = renderer
        .load_model(&ModelData::from_glb_bytes(glb, "voiture.glb").unwrap())
        .unwrap();
    let instances = [ModelInstance::new(id, Mat4::IDENTITY)];
    let camera = Camera3d::look_at(Vec3::new(3.4, 1.7, 3.8), Vec3::new(0.0, 0.5, 0.2));
    renderer
        .render_3d(&Frame3d::new(camera, &instances))
        .unwrap()
}

#[test]
fn every_map_is_compressed_and_the_picture_stays() {
    let mut renderer = OffscreenRenderer::new(320, 180).unwrap();
    let before = shot(&mut renderer, CAR);
    for target in [
        TextureTarget::Pc,
        TextureTarget::Mobile,
        TextureTarget::MobileEtc2,
    ] {
        let packed = compress_glb(CAR, TextureMode::Auto, target)
            .unwrap()
            .unwrap();
        let model = ModelData::from_glb_bytes(&packed, "voiture.glb").unwrap();
        assert!(model.notes.is_empty(), "{:?}", model.notes);
        let done = se_assetpipe::glb::describe_glb("voiture.glb", CAR, &packed);
        assert_eq!(done.len(), model.images.len(), "{done:?}");
        let normals = done.iter().filter(|t| !t.format.contains("sRGB")).count();
        println!("{target:?} : {normals} reliefs, {} Ko", packed.len() / 1024);
        assert_eq!(normals, 3, "{done:?}");
        let after = shot(&mut renderer, &packed);
        let sum: u64 = (before.rgba().iter().zip(after.rgba()))
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum();
        let mean = sum as f32 / before.rgba().len() as f32;
        println!("écart moyen {mean}");
        assert!(mean < 2.0, "{target:?} : écart moyen {mean} / 255");
    }
}
