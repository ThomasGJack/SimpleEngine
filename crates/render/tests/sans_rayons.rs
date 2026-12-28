//! Téléphones, navigateurs et cartes sans ray tracing n'ont droit qu'à seize images par shader :
//! la mer en lisait dix-sept et ne s'y dessinait pas, sans que les machines d'essai, qui en ont
//! davantage, ne le montrent. Ici le périphérique est créé avec les limites d'un tel appareil.
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use glam::{Mat4, Vec2, Vec3};
use se_render::{
    Camera3d, Frame3d, GpuContext, LiquidLook, ModelData, ModelInstance, OffscreenRenderer,
    PostSettings, Quality, SeaView, Sky, WaterSurface,
};
use se_sea::{SeaNow, Train};

/// Moteur de rendu tel qu'une machine sans ray tracing l'obtient.
fn modest() -> Option<OffscreenRenderer> {
    let instance = GpuContext::create_instance();
    let adapter =
        match pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        {
            Ok(a) => a,
            Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("test GPU ignoré : {e}");
                return None;
            }
            Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
        };
    let wanted = GpuContext::device_descriptor(&adapter);
    assert_eq!(
        wanted.required_limits.max_sampled_textures_per_shader_stage,
        16
    );
    let (device, queue) = pollster::block_on(adapter.request_device(&wanted)).unwrap();
    let gpu = GpuContext::from_parts(instance, adapter, device, queue);
    gpu.health.set_strict(false);
    Some(OffscreenRenderer::with_gpu(gpu, 160, 90).unwrap())
}

#[test]
fn the_sea_is_drawn_without_ray_tracing() {
    let Some(mut r) = modest() else { return };
    let ground = r
        .load_model(&ModelData::plane(200.0, [0.9, 0.1, 0.1, 1.0]))
        .unwrap();
    let scene = [ModelInstance::new(
        ground,
        Mat4::from_translation(Vec3::Y * -20.0),
    )];
    let train = Train {
        height: 0.6,
        period: 5.0,
        toward: Vec2::X,
    };
    let sea = [WaterSurface {
        ice: 0.0,
        center: Vec3::ZERO,
        size: Vec2::splat(200.0),
        river: false,
        wave_height: 0.0,
        flow: Vec2::ZERO,
        depth: 20.0,
        wakes: None,
        look: LiquidLook::painted(Vec3::new(0.1, 0.3, 0.4)),
        flowing: None,
        sea: Some(SeaView {
            now: Arc::new(SeaNow::regular(train, 0.0, None)),
            time: 0.0,
        }),
    }];
    let camera = Camera3d::look_at(Vec3::new(0.0, 6.0, 12.0), Vec3::ZERO);
    for quality in [Quality::Low, Quality::High] {
        let dry = Frame3d {
            continuous: true,
            sky: Some(Sky::default()),
            post: PostSettings::preset(quality),
            ..Frame3d::new(camera, &scene)
        };
        let wet = Frame3d {
            water: &sea,
            ..dry.clone()
        };
        // Rouge vers le bas de l'image : le fond, que la mer cache.
        let mut red = |frame: &Frame3d<'_>| {
            let image = r.render_3d(frame).unwrap();
            let report = r.gpu().health.report();
            assert_eq!(report.validation_errors, 0, "{quality:?} : {report:?}");
            i32::from(image.rgba()[(70 * 160 + 80) * 4])
        };
        let before = red(&dry);
        let started = std::time::Instant::now();
        // La mer se compile à côté de la partie, puis se montre.
        while (red(&wet) - before).abs() < 30 {
            assert!(
                started.elapsed().as_secs() < 120,
                "{quality:?} : pas de mer"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}
