//! Phase 123 — fumée et feu volumétriques : images et mesures.
//!
//! `cargo run -p se_render --release --example fumee -- <effet> <instant> [qualité] [sortie.png]`
//! Effets : `feu`, `fumee`, `explosion`.

use anyhow::{Context, Result};
use glam::{Mat4, Vec3};
use se_render::{
    Camera3d, DirectionalLight, Frame3d, MaterialOverride, ModelInstance, OffscreenRenderer,
    PostSettings, Quality, VolumeParams, VolumeSystem,
};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let effect = args.first().map_or("feu", String::as_str);
    let time: f32 = args.get(1).map_or(Ok(3.0), |t| t.parse())?;
    let quality = args
        .get(2)
        .and_then(|q| Quality::parse(q))
        .unwrap_or(Quality::Low);
    let out = args.get(3).cloned().unwrap_or_else(|| "fumee.png".into());
    let day = args.get(4).is_some_and(|d| d == "jour");
    let size: u32 = args.get(5).map_or(Ok(480), |t| t.parse())?;

    let mut r = OffscreenRenderer::new(size, size * 9 / 16)?;
    let cube = r.load_model(&se_render::ModelData::cube(1.0, [1.0; 4]))?;
    let place = |scale: Vec3, at: Vec3, color: [f32; 4]| {
        let mut i = ModelInstance::new(
            cube,
            Mat4::from_scale_rotation_translation(scale, glam::Quat::IDENTITY, at),
        );
        i.material = Some(MaterialOverride {
            base_color: color,
            roughness: 0.8,
            ..MaterialOverride::default()
        });
        i
    };
    let instances = [
        place(Vec3::new(40.0, 1.0, 40.0), Vec3::new(0.0, -0.5, 0.0), [0.35, 0.34, 0.32, 1.0]),
        place(Vec3::new(1.0, 1.6, 1.0), Vec3::new(-2.4, 0.8, -1.0), [0.6, 0.3, 0.2, 1.0]),
        place(Vec3::new(0.6, 0.6, 0.6), Vec3::new(1.8, 0.3, 1.0), [0.3, 0.4, 0.6, 1.0]),
    ];
    let turbulence: f32 = args.get(6).map_or(Ok(0.3), |t| t.parse())?;
    let mut params = match effect {
        "explosion" => VolumeParams {
            size: Vec3::new(9.0, 9.0, 9.0),
            heat_kw: 0.0,
            burst_kg: 0.6,
            soot_yield: 0.08,
            ..VolumeParams::default()
        },
        "fumee" => VolumeParams {
            size: Vec3::new(4.0, 6.0, 4.0),
            heat_kw: 0.0,
            smoke_rate: 1.0,
            albedo: Vec3::splat(0.9),
            ..VolumeParams::default()
        },
        _ => VolumeParams::default(),
    };
    params.turbulence = turbulence;
    let volumes = [VolumeSystem {
        key: 1,
        position: Vec3::ZERO,
        params,
    }];
    let far = if effect == "explosion" { 1.6 } else { 1.0 };
    let camera = Camera3d::look_at(
        Vec3::new(0.0, 2.0, 7.0) * far,
        Vec3::new(0.0, 1.7, 0.0) * far,
    );
    let frame = Frame3d {
        light: if day {
            DirectionalLight::default()
        } else {
            DirectionalLight {
                intensity: 0.02,
                ambient: Vec3::splat(0.004),
                ..DirectionalLight::default()
            }
        },
        clear_color: if day { [0.3, 0.45, 0.7, 1.0] } else { [0.002, 0.003, 0.006, 1.0] },
        post: PostSettings::preset(quality),
        volumes: &volumes,
        time,
        ..Frame3d::new(camera, &instances)
    };
    let start = std::time::Instant::now();
    let image = r.render_3d(&frame)?;
    println!("rendu : {:.1} s", start.elapsed().as_secs_f32());
    for (_, report) in r.renderer_3d()?.volume_reports() {
        println!("{report:#?}");
    }
    std::fs::write(&out, image.to_png()?).context(out)?;
    Ok(())
}
