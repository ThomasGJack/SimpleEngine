//! Coût du tissu vivant sur la carte graphique, étape par étape : des coureurs en t-shirt et
//! short, écrits dans des tampons de sommets comme dans le jeu, sans le reste du moteur.
//!
//! `cargo run --release -p se_cloth --example banc_tissu -- [corps] [finesse] [images]`

use std::sync::Arc;

use anyhow::{Context, Result};
use glam::Vec3;
use se_cloth::living::trial::{Air, Runner};
use se_cloth::living::{Drive, GpuLoom, Output};
use se_render::GpuContext;

/// Pas d'une image à 60 images par seconde.
const STEPS: u32 = 15;

/// Images relevées sans chaque étape.
const REPEATS: usize = 15;

/// Étapes retirées ensemble.
const WITHOUT: [(&str, &[&str]); 7] = [
    ("prévoir", &["predict"]),
    ("tendre", &["tighten", "tighten_near"]),
    ("séparer", &["hold_apart"]),
    ("chercher les voisins", &["look_around"]),
    ("montrer", &["refine", "lay", "show"]),
    (
        "aucun pas",
        &["predict", "tighten", "tighten_near", "hold_apart"],
    ),
    ("rien d'autre que les pas", &NOT_STEPS),
];

const NOT_STEPS: [&str; 6] = [
    "pose_body",
    "pose_piece",
    "clear",
    "insert_seeds",
    "insert_cloth",
    "look_around",
];

fn main() -> Result<()> {
    let args: Vec<usize> = (std::env::args().skip(1))
        .map(|a| {
            a.parse()
                .context("nombres attendus : corps, finesse, images")
        })
        .collect::<Result<_>>()?;
    let get = |k: usize, other: usize| args.get(k).copied().unwrap_or(other);
    let (bodies, level, images) = (get(0, 10), get(1, 1), get(2, 60).max(2));
    let gpu = GpuContext::new_headless()?;
    println!("{}", gpu.adapter_summary());
    let runner = Runner::reference()?;
    let wears = runner.outfit(1)?;
    let air = Runner::breeze(Air::Headwind);
    let mut loom = GpuLoom::new(&gpu);
    // Deux faces par vêtement : chaque sommet du tissu est montré deux fois.
    let maps: Vec<Arc<Vec<u32>>> = (wears.iter())
        .map(|w| {
            Arc::new(
                (0..w.shape.rest.len() as u32)
                    .flat_map(|i| [i, i])
                    .collect(),
            )
        })
        .collect();
    let shown = |map: &Arc<Vec<u32>>| {
        Some(Output {
            buffer: gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("banc_tissu"),
                size: map.len() as u64 * 32,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            }),
            map: Arc::clone(map),
        })
    };
    let ids = (0..bodies)
        .map(|_| {
            let outputs = maps.iter().map(shown).collect();
            let id = loom.add(&gpu, Some(runner.body()), &wears, outputs)?;
            id.context("plus de place sur la carte")
        })
        .collect::<Result<Vec<_>>>()?;
    let advance = |loom: &mut GpuLoom, n: usize| {
        let drives: Vec<Drive> = (ids.iter())
            .map(|id| Drive {
                id: *id,
                bones: runner.bones(n * 2),
                pieces: vec![(level, Some(air)); 2],
                shift: Vec3::ZERO,
                reset: false,
                pull: 0.0,
                quiet: 0,
            })
            .collect();
        let start = std::time::Instant::now();
        loom.frame(&gpu, &drives, if n == 0 { 0 } else { STEPS });
        let cpu = start.elapsed().as_secs_f64() * 1e3;
        (cpu, loom.wait(&gpu).map_or(0.0, f64::from))
    };
    let mut times: Vec<(f64, f64)> = (0..images).map(|n| advance(&mut loom, n)).collect();
    let mut middle = |of: fn(&(f64, f64)) -> f64| {
        times.sort_by(|a, b| of(a).total_cmp(&of(b)));
        of(&times[times.len() / 2])
    };
    println!(
        "{bodies} corps, finesse {level} : carte graphique {:.3} ms, processeur {:.3} ms",
        middle(|t| t.1),
        middle(|t| t.0)
    );
    // Ce que gagne une image à qui il manque une étape ; trois images entières entre deux pour que
    // le tissu revienne à lui.
    let mut n = images;
    for (name, stages) in WITHOUT {
        let mut found = Vec::new();
        for _ in 0..REPEATS {
            loom.leave_out(&[]);
            for k in 0..3 {
                advance(&mut loom, n + k);
            }
            let whole = advance(&mut loom, n + 3).1;
            loom.leave_out(stages);
            let less = advance(&mut loom, n + 4).1;
            found.push((whole, less));
            n += 5;
        }
        let half = |of: fn(&(f64, f64)) -> f64| {
            let mut all: Vec<f64> = found.iter().map(of).collect();
            all.sort_by(f64::total_cmp);
            all[all.len() / 2]
        };
        println!(
            "    sans {name:28} {:.3} ms au lieu de {:.3}",
            half(|t| t.1),
            half(|t| t.0)
        );
    }
    loom.leave_out(&[]);
    loom.profile(true);
    advance(&mut loom, n);
    for c in loom.costs().context("carte sans horodatage")? {
        println!(
            "    {:13} {:8.3} ms, {:4} lancements, {:6} groupes",
            c.name, c.ms, c.launches, c.groups
        );
    }
    Ok(())
}
