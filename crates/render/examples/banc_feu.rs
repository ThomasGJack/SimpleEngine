//! Phase 191 : banc d'un feu face aux lois publiées.
//! `cargo run --release -p se_render --example banc_feu -- [puissance kW] [diamètre m] [qualité] [secondes] [détail 0 à 1] [vent m/s à 2 m]`
//!
//! `-- cout [qualité] [images]` : temps de carte graphique par image en 1920 × 1080, pour un feu de
//! camp proche puis dix feux, à comparer à la même image sans feu ; le détail de chaque étape suit.
#![allow(clippy::unwrap_used)]

use glam::{Mat4, Quat, Vec3};
use se_ecs::{plume_temperature, plume_velocity, puffing};
use se_render::{
    Camera3d, FireTrialAsk, Frame3d, ModelData, ModelInstance, OffscreenRenderer, PostSettings,
    Quality, VolumeParams, VolumeSystem, flame_height,
};

fn quality(name: Option<&String>) -> Quality {
    name.and_then(|n| Quality::parse(n))
        .unwrap_or(Quality::High)
}

fn campfire(key: u64, position: Vec3, detail: f32) -> VolumeSystem {
    VolumeSystem {
        key,
        position,
        params: VolumeParams {
            size: Vec3::new(2.4, 3.5, 2.4),
            radius: 0.23,
            heat_kw: 100.0,
            soot_yield: 0.015,
            detail,
            ..VolumeParams::default()
        },
    }
}

/// Coût des feux : même image à 60 par seconde, sans feu puis avec, dans la même séance.
fn cost(quality: Quality, images: u32) {
    let mut r = OffscreenRenderer::new(1920, 1080).unwrap();
    println!(
        "{} ; {quality:?}, {images} images",
        r.gpu().adapter_summary()
    );
    if !r.gpu_timing_supported() {
        println!("cette carte ne mesure pas ses temps : rien à lire");
        return;
    }
    let cube = r
        .load_model(&ModelData::cube(1.0, [0.4, 0.4, 0.4, 1.0]))
        .unwrap();
    let floor = Mat4::from_scale_rotation_translation(
        Vec3::new(80.0, 1.0, 80.0),
        Quat::IDENTITY,
        Vec3::NEG_Y * 0.5,
    );
    let floor = [ModelInstance::new(cube, floor)];
    let near = campfire(1, Vec3::ZERO, 1.0);
    // Un feu proche, trois à une dizaine de mètres, six plus loin.
    let ten = |details: [f32; 3]| -> Vec<VolumeSystem> {
        (0..10)
            .map(|k| {
                let (side, away) = ((k * 7 % 10) as f32 - 4.5, k as f32 * 3.0);
                let detail = match k {
                    0 => details[0],
                    1..4 => details[1],
                    _ => details[2],
                };
                campfire(k + 10, Vec3::new(side * away * 0.12, 0.0, -away), detail)
            })
            .collect()
    };
    let cases = [
        ("sans feu", Vec::new()),
        ("un feu à 3 m", vec![near]),
        ("dix feux, détail partagé", ten([1.0, 0.7, 0.5])),
        ("dix feux, tous au plus fin", ten([1.0; 3])),
        // Le dixième de cet écart est `REFERENCE_MS` de `se_client::fire_detail`.
        ("dix feux, tous au plus gros", ten([0.5; 3])),
        ("sans feu, de nouveau", Vec::new()),
    ];
    let camera = Camera3d::look_at(Vec3::new(0.4, 1.5, 3.0), Vec3::new(0.0, 0.8, 0.0));
    let warmup = images.min(120);
    let mut bare = 0.0;
    for (name, volumes) in cases {
        let mut costs = Vec::new();
        let mut passes = std::collections::BTreeMap::<String, f32>::new();
        // Les premières images préparent les shaders et laissent les feux s'installer.
        for i in 0..images + warmup {
            let frame = Frame3d {
                volumes: &volumes,
                time: i as f32 / 60.0,
                dt: 1.0 / 60.0,
                continuous: true,
                post: PostSettings::preset(quality),
                ..Frame3d::new(camera, &floor)
            };
            r.draw_3d(&frame).unwrap();
            r.gpu().wait_idle().unwrap();
            if i >= warmup {
                let profile = r.renderer_3d().unwrap().profile();
                costs.push(profile.gpu_ms);
                for pass in &profile.passes {
                    *passes.entry(pass.name.clone()).or_default() += pass.ms / images as f32;
                }
            }
        }
        costs.sort_by(f32::total_cmp);
        let mean = costs.iter().sum::<f32>() / costs.len() as f32;
        let slow = costs[costs.len() * 99 / 100];
        if volumes.is_empty() && bare == 0.0 {
            bare = mean;
        }
        println!(
            "{name:28} {mean:6.2} ms ({:+.2}), 1 % des images au-dessus de {slow:.2} ms",
            mean - bare
        );
        for (name, ms) in passes.iter().filter(|(_, ms)| **ms > 0.02) {
            println!("    {ms:6.3} ms  {name}");
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "cout") {
        let images = args.get(2).map_or(600, |v| v.parse().unwrap());
        return cost(quality(args.get(1)), images);
    }
    let number = |i: usize, d: f32| args.get(i).map_or(d, |v| v.parse().unwrap());
    let (power, diameter) = (number(0, 60.0), number(1, 0.4));
    let quality = quality(args.get(2));
    let law = flame_height(power, diameter);
    let height = 3.2 * law + 0.5 * diameter;
    let width = (3.0 * diameter).max(0.65 * height + 0.5 * diameter);
    let system = VolumeSystem {
        key: 1,
        position: Vec3::ZERO,
        params: VolumeParams {
            size: Vec3::new(width, height, width),
            radius: 0.5 * diameter,
            heat_kw: power,
            soot_yield: 0.015,
            detail: number(4, 1.0),
            wind: Vec3::X * number(5, 0.0),
            wind_height: 2.0,
            ..VolumeParams::default()
        },
    };
    let mut r = OffscreenRenderer::new(64, 64).unwrap();
    let (gpu, three) = r.gpu_and_renderer_3d().unwrap();
    let start = std::time::Instant::now();
    let ask = FireTrialAsk {
        quality,
        seconds: number(3, 30.0),
        ..FireTrialAsk::default()
    };
    let t = three.fire_trial(gpu, &system, &[], &ask).unwrap();
    println!(
        "{power} kW sur {diameter} m, {quality:?} : {} cellules de {:.1} cm, {:.0} s de calcul",
        t.cells,
        t.cell * 100.0,
        start.elapsed().as_secs_f32()
    );
    println!(
        "chaleur {:.1} kW ; flamme {:.2} m (loi {law:.2}, {:+.0} %) ; battement {:.2} Hz (loi {:.2}, {:+.0} %)",
        t.heat_kw,
        t.flame_height,
        100.0 * (t.flame_height / law - 1.0),
        t.puffing,
        puffing(diameter),
        100.0 * (t.puffing / puffing(diameter) - 1.0),
    );
    for k in 1.. {
        let z = law * 0.1875 * 2.0 * k as f32;
        if z > 0.9 * height {
            break;
        }
        let s = t.at(z);
        let (lt, lv) = (plume_temperature(power, z), plume_velocity(power, z));
        println!(
            "{z:.2} m : +{:4.0} K (loi {lt:4.0}, {:+4.0} %)  {:.2} m/s (loi {lv:.2}, {:+4.0} %)  flamme {:3.0} %",
            s.excess,
            100.0 * (s.excess / lt - 1.0),
            s.rise,
            100.0 * (s.rise / lv - 1.0),
            s.presence * 100.0
        );
    }
}
