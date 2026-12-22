//! Occlusion ambiante d'écran : un sol nu garde toute sa lumière, même vu de biais, et le pied
//! d'un objet reste assombri.
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_render::{
    AntiAliasing, Camera3d, DirectionalLight, Frame3d, ModelData, ModelInstance, OffscreenRenderer,
    PostSettings, Quality,
};

fn settings(quality: Quality, ssao: bool) -> PostSettings {
    let mut post = PostSettings::preset(quality);
    post.exposure.auto = false;
    post.anti_aliasing = AntiAliasing::None;
    post.bloom.enabled = false;
    post.vignette.enabled = false;
    post.gi.enabled = false;
    post.lueur.enabled = false;
    post.reflections.enabled = false;
    post.contact_shadows.enabled = false;
    post.ssr.enabled = false;
    post.ray_tracing.enabled = false;
    post.shadows.enabled = false;
    post.ssao.enabled = ssao;
    post.ssao.intensity = 1.0;
    post
}

#[test]
fn a_bare_floor_is_not_darkened_at_any_angle() {
    let mut r = match OffscreenRenderer::new(96, 96) {
        Ok(r) => r,
        Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {e}");
            return;
        }
        Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
    };
    let floor = r
        .load_model(&ModelData::plane(4000.0, [0.5, 0.5, 0.5, 1.0]))
        .unwrap();
    let cube = r
        .load_model(&ModelData::cube(1.0, [0.5, 0.5, 0.5, 1.0]))
        .unwrap();
    let bare = [ModelInstance::new(floor, Mat4::IDENTITY)];
    let furnished = [
        bare[0],
        ModelInstance::new(cube, Mat4::from_translation(Vec3::new(0.0, 0.5, -0.55))),
    ];
    // Lumière moyenne au milieu de l'image, rapportée à l'image sans occlusion.
    let mut kept = |quality, scene: &[ModelInstance], eye: Vec3| {
        let mut light = |ssao| {
            let camera = Camera3d::look_at(eye, Vec3::ZERO);
            let image = r
                .render_3d(&Frame3d {
                    // Lumière ambiante seule : l'occlusion ne retire rien au soleil.
                    light: DirectionalLight {
                        intensity: 0.0,
                        ambient: Vec3::ONE,
                        ..DirectionalLight::default()
                    },
                    post: settings(quality, ssao),
                    ..Frame3d::new(camera, scene)
                })
                .unwrap();
            let mut sum = 0.0;
            for y in 44..52 {
                for x in 44..52 {
                    let v = f32::from(image.rgba()[((y * 96 + x) * 4 + 1) as usize]) / 255.0;
                    sum += v.powf(2.2);
                }
            }
            sum
        };
        light(true) / light(false)
    };
    for quality in [Quality::Medium, Quality::High, Quality::Ultra] {
        for angle in [0.5_f32, 40.0, 60.0, 70.0, 80.0, 85.0, 88.0] {
            let (sin, cos) = angle.to_radians().sin_cos();
            let part = kept(quality, &bare, Vec3::new(0.0, 20.0 * cos, 20.0 * sin));
            println!("{quality:?} {angle:>5}° : {part:.3}");
            // Un niveau d'image sur 255 vaut ici 1 %.
            assert!((part - 1.0).abs() < 0.011, "{quality:?} {angle}° : {part}");
        }
        let foot = kept(quality, &furnished, Vec3::new(0.0, 2.0, 2.0));
        println!("{quality:?} pied d'un cube : {foot:.3}");
        // Le reflet garde plus de lumière que le diffus : jamais autant assombri que `ao` seul.
        assert!(foot < 0.92, "{quality:?} : {foot}");
    }
}
