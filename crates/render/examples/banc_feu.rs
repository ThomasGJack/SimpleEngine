//! Phase 191 : banc d'un feu face aux lois publiées.
//! `cargo run --release -p se_render --example banc_feu -- [puissance kW] [diamètre m] [qualité] [secondes] [détail 0 à 1] [vent m/s à 2 m]`
#![allow(clippy::unwrap_used)]

use glam::Vec3;
use se_ecs::{plume_temperature, plume_velocity, puffing};
use se_render::{
    FireTrialAsk, OffscreenRenderer, Quality, VolumeParams, VolumeSystem, flame_height,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize, d: f32| args.get(i).map_or(d, |v| v.parse().unwrap());
    let (power, diameter) = (number(0, 60.0), number(1, 0.4));
    let quality = match args.get(2).map(String::as_str) {
        Some("low") => Quality::Low,
        Some("medium") => Quality::Medium,
        Some("ultra") => Quality::Ultra,
        _ => Quality::High,
    };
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
