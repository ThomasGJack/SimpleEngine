//! Écoulement complet sans image : temps de calcul de chaque étape et mesures de la flaque.
//!
//! ```text
//! cargo run --release -p se_liquid --example banc_liquide -- [--liquids honey,water]
//!     [--seconds 4] [--cells 8000]
//! ```
//!
//! Chaque liquide coule d'un bec de 5 mm (15 ml/s) dans un bac de 8 cm, comme dans
//! `banc_ecoulement`. `--cells` : cellules au plus par liquide, au-delà elles grossissent.

use std::time::Instant;

use glam::Vec3;
use se_liquid::bulk::{Bulk, Effort, Liquid, Nozzle};

const RADIUS: f32 = 0.005;
const RATE: f32 = 15e-6;
const FALL: f32 = 0.09;

/// Fond, et quatre parois de 2 mm.
fn tray(p: Vec3, cell: f32) -> (f32, Vec3) {
    let pad = (0.5 * cell - 0.001).max(0.0);
    let slab = |a: f32, y: f32, z: f32| {
        let q = Vec3::new(a.abs() - 0.001, (y - 0.007).abs() - 0.007, z.abs() - 0.04);
        q.max(Vec3::ZERO).length() + q.max_element().min(0.0) - pad
    };
    let sides = [
        slab(p.x - 0.04, p.y, p.z),
        slab(p.x + 0.04, p.y, p.z),
        slab(p.z - 0.04, p.y, p.x),
        slab(p.z + 0.04, p.y, p.x),
    ];
    let far = sides.into_iter().fold(p.y, f32::min);
    (far.min(4.0 * cell), Vec3::ZERO)
}

fn main() -> Result<(), String> {
    let mut liquids = vec!["honey".to_owned(), "water".to_owned()];
    let (mut seconds, mut cells) = (4, 8000);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value = args.next().ok_or(format!("{arg} attend une valeur"))?;
        let number = || value.parse::<usize>().map_err(|e| format!("{arg} : {e}"));
        match arg.as_str() {
            "--liquids" => liquids = value.split(',').map(str::to_owned).collect(),
            "--seconds" => seconds = number()?,
            "--cells" => cells = number()?,
            other => {
                return Err(format!(
                    "option « {other} » inconnue ; options : --liquids, --seconds, --cells"
                ));
            }
        }
    }
    let library = se_matter::Library::builtin().map_err(|e| e.to_string())?;
    println!(
        "{} fils, {cells} cellules au plus",
        se_core::worker_threads()
    );
    for name in liquids {
        let fluid = library.fluid(&name).map_err(|e| e.to_string())?;
        let mut bulk = Bulk::new(Liquid::of(&fluid, None), RADIUS / 3.3);
        bulk.nozzles.push(Nozzle {
            at: Vec3::new(0.0, FALL, 0.0),
            velocity: Vec3::NEG_Y * RATE / (std::f32::consts::PI * RADIUS * RADIUS),
            radius: RADIUS,
            open: true,
        });
        for second in 1..=seconds {
            let (mut flow, mut skin, mut worst, mut steps) = (0.0, 0.0, 0.0_f64, 0);
            let (mut parts, mut rounds) = ([0.0; 4], [0, 0]);
            for _ in 0..60 {
                let cell = bulk.cell();
                let clock = Instant::now();
                steps += bulk.advance(1.0 / 60.0, &|p| tray(p, cell));
                let one = clock.elapsed().as_secs_f64() * 1e3;
                std::hint::black_box(bulk.skin());
                let all = clock.elapsed().as_secs_f64() * 1e3;
                (flow, skin, worst) = (flow + one, skin + all - one, worst.max(all));
                let effort: Effort = bulk.effort();
                for (sum, s) in parts.iter_mut().zip(effort.seconds) {
                    *sum += f64::from(s) * 1e3 / 60.0;
                }
                rounds[0] += effort.pressure_rounds;
                rounds[1] += effort.viscous_rounds;
                while bulk.parcels.len() > cells * 8 {
                    bulk.coarsen();
                }
            }
            let low: Vec<f32> = (bulk.parcels.iter())
                .map(|p| p.at.y)
                .filter(|y| *y < 0.03)
                .collect();
            println!(
                "{name:>10} {second} s : {:.2} ms par image (pire {worst:.2}) et peau {:.2} ; \
                 {:.1} pas, le dernier : grille {:.2}, viscosité {:.2} ({} tours), \
                 pression {:.2} ({} tours), particules {:.2} ; {} cellules de {:.2} mm, \
                 {} particules, {:.2} ml à {:.2} mm en moyenne",
                flow / 60.0,
                skin / 60.0,
                f64::from(steps) / 60.0,
                parts[0],
                parts[1],
                rounds[1] / 60,
                parts[2],
                rounds[0] / 60,
                parts[3],
                bulk.effort().cells,
                bulk.cell() * 1e3,
                bulk.parcels.len(),
                bulk.volume() * 1e6,
                low.iter().sum::<f32>() / low.len().max(1) as f32 * 1e3,
            );
        }
    }
    Ok(())
}
