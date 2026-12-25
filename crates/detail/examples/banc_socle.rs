//! Coût du socle lui-même (phase 184) : moins de 0,2 ms par image pour 10 000 zones.
//!
//! `cargo run --release -p se_detail --example banc_socle`

#![allow(clippy::print_stdout)]

use std::time::Instant;

use glam::{DVec3, Vec3};
use se_detail::{Detail, DetailSettings, Eye, Law, Need, Pool, Spec, ZoneId};

const ZONES: u32 = 10_000;
const IMAGES: u32 = 600;

fn main() {
    let mut detail = Detail::default();
    let id = detail.join(Spec::new("banc", "banc", Pool::Gpu, Law::new(5, 4.0, 8.0)));
    detail.set_settings(DetailSettings {
        frame_ms: Some(16.0),
        ..DetailSettings::default()
    });
    let place = |i: u32| DVec3::new(f64::from(i % 100), 0.0, -f64::from(i / 100));
    for i in 0..ZONES {
        let zone = detail.zones_mut(id).add();
        if i % 100 > 0 {
            detail.zones_mut(id).link(ZoneId(i - 1), zone);
        }
    }
    let mut times: Vec<f64> = (0..IMAGES)
        .map(|image| {
            let at = DVec3::new(50.0, 2.0, 40.0 - f64::from(image) * 0.2);
            let eye = Eye::new(at, Vec3::NEG_Z, 1.0, 1920.0, 1080.0);
            let start = Instant::now();
            let zones = detail.zones_mut(id);
            for i in 0..ZONES {
                let error = eye.pixels(place(i), 0.7, 0.05);
                zones.set(ZoneId(i), Need { error, work: 1.0 });
            }
            detail.plan(Pool::Gpu, 1.0 / 60.0);
            start.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    times.sort_by(f64::total_cmp);
    println!(
        "{ZONES} zones : {:.3} ms par image (médiane), {:.3} ms au pire de 99 %",
        times[times.len() / 2],
        times[times.len() * 99 / 100]
    );
}
