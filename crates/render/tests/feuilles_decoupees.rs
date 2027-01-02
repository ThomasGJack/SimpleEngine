//! Feuilles découpées par leur texture, sous un soleil ray tracé : leur ombre a la forme de la
//! feuille, avec autant de lumière qu'avant.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_render::{
    AlphaMode, Camera3d, Frame3d, ImageData, MaterialOverride, ModelData, ModelInstance,
    OffscreenRenderer, PostSettings, Quality, Vertex3d,
};

const SIZE: u32 = 128;

/// Feuille horizontale de 2 m, pleine sur sa moitié x < 0.
fn half_leaf() -> ModelData {
    let pixels = (0..32 * 32)
        .flat_map(|k| [255, 255, 255, if k % 32 < 16 { 255 } else { 0 }])
        .collect();
    let corner = |x: f32, z: f32| Vertex3d {
        position: [x, 0.0, z],
        normal: [0.0, 1.0, 0.0],
        uv: [x * 0.5 + 0.5, z * 0.5 + 0.5],
    };
    let mut leaf = ModelData::plane(2.0, [1.0; 4]);
    leaf.meshes[0].vertices = vec![
        corner(-1.0, -1.0),
        corner(-1.0, 1.0),
        corner(1.0, 1.0),
        corner(1.0, -1.0),
    ];
    leaf.meshes[0].indices = vec![0, 1, 2, 0, 2, 3];
    leaf.materials[0].base_color_texture = Some(0);
    leaf.materials[0].maps.alpha = AlphaMode::Cut(0.5);
    leaf.images = vec![ImageData::from_rgba(32, 32, pixels).unwrap()];
    leaf
}

#[test]
fn a_leaf_casts_the_shadow_of_its_shape() {
    let Ok(mut renderer) = OffscreenRenderer::new(SIZE, SIZE) else {
        eprintln!("pas de GPU : test ignoré");
        return;
    };
    if !renderer.gpu().ray_tracing().ray_query {
        eprintln!("GPU sans ray tracing : test ignoré");
        return;
    }
    let plane = ModelData::plane(20.0, [1.0; 4]);
    let plane = renderer.load_model(&plane).unwrap();
    let leaf = renderer.load_model(&half_leaf()).unwrap();
    let ground = ModelInstance {
        material: Some(MaterialOverride {
            base_color: [0.4, 0.4, 0.4, 1.0],
            roughness: 1.0,
            ..MaterialOverride::default()
        }),
        ..ModelInstance::new(plane, Mat4::IDENTITY)
    };
    // La caméra est sous la feuille, qu'elle ne voit pas.
    let over = ModelInstance::new(leaf, Mat4::from_translation(Vec3::Y * 3.0));
    let camera = Camera3d::look_at(Vec3::new(0.0, 2.0, 0.001), Vec3::ZERO);
    let mut post = PostSettings::preset(Quality::Low);
    post.exposure.auto = false;
    post.bloom.enabled = false;
    let mut shot = |instances: &[ModelInstance]| {
        let mut f = Frame3d {
            post: post.clone(),
            continuous: true,
            ..Frame3d::new(camera, instances)
        };
        f.light.direction = Vec3::NEG_Y;
        f.light.intensity = 2.0;
        f.light.ambient = Vec3::ZERO;
        f.light.shadows = true;
        f.ray_traced_shadows = true;
        for _ in 0..3 {
            renderer.draw_3d(&f).unwrap();
        }
        let image = renderer.render_3d(&f).unwrap();
        // Clarté au sol, 50 cm à gauche puis à droite du milieu.
        [-0.5_f32, 0.5].map(|x| {
            let p = camera.view_projection(1.0) * Vec3::new(x, 0.0, 0.0).extend(1.0);
            let at = ((p.x / p.w * 0.5 + 0.5) * SIZE as f32) as u32;
            f32::from(image.pixel(at, SIZE / 2).unwrap()[1])
        })
    };
    let open = shot(&[ground])[0];
    let [shade, light] = shot(&[ground, over]);
    println!("sans feuille {open}, sous la feuille {shade}, sous le vide {light}");
    assert!(open > 60.0 && shade < 0.1 * open && light > 0.97 * open);
    // À demi effacée, elle laisse passer une part de lumière, partout la même.
    let faded = ModelInstance {
        tint: [1.0, 1.0, 1.0, 0.5],
        ..over
    };
    let [left, right] = shot(&[ground, faded]);
    println!("à demi effacée {left} et {right}");
    assert!((left - right).abs() <= 2.0 && left > shade + 20.0 && left < 0.97 * open);
}
