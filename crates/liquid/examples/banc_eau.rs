//! Banc de la phase 161 : un barrage rompu inonde une ville de 1 km.
//!
//! ```text
//! cargo run --release -p se_liquid --example banc_eau -- [cases par côté] [côté d'une case, m] [fils]
//! ```
//!
//! Affiche le temps de calcul par tick (seuil de la phase : 5 ms sur le PC fixe) et l'empreinte
//! de l'état, la même quel que soit le nombre de fils.

use std::time::Instant;

use se_liquid::{FlowGrid, Flowing};

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let mut number = |default: f32| args.next().and_then(|a| a.parse().ok()).unwrap_or(default);
    let (side, cell, threads) = (number(512.0) as u32, number(2.0), number(0.0) as usize);
    se_core::set_worker_threads(threads);
    let mut town = FlowGrid::new([side, side], cell)?;
    // Îlots de 40 m séparés par des rues de 12 m, derrière un lac de 150 m.
    let at = |i: u32| (i as f32 + 0.5) * cell;
    for z in 0..side {
        for x in 0..side {
            let block = at(x) > 180.0 && at(x) % 52.0 < 40.0 && at(z) % 52.0 < 40.0;
            let ground = (side - x) as f32 * cell * 0.004;
            town.set_bed(x, z, ground + if block { 15.0 } else { 0.0 });
        }
    }
    let shore = side as f32 * cell * 0.004;
    town.fill(shore + 8.0, |x, _| at(x) < 150.0);
    let ticks = 1200;
    let mut times = Vec::with_capacity(ticks);
    let mut steps = 0;
    for _ in 0..ticks {
        let start = Instant::now();
        town.step(Flowing::WATER, 0.05);
        times.push(start.elapsed().as_secs_f64() * 1e3);
        steps += town.substeps();
    }
    let calculated = town.activity();
    times.sort_by(f64::total_cmp);
    println!(
        "{side} × {side} cases de {cell} m, {ticks} ticks : moyenne {:.2} ms, 95 % sous {:.2} ms, pire {:.2} ms",
        times.iter().sum::<f64>() / ticks as f64,
        times[ticks * 95 / 100],
        times[ticks - 1]
    );
    println!(
        "{:.2} pas par tick, {:.0} % de la grille en mouvement à la fin, écart de volume {} m³, empreinte {:016x}",
        f64::from(steps) / ticks as f64,
        calculated * 100.0,
        town.drift(),
        town.fingerprint()
    );
    Ok(())
}
