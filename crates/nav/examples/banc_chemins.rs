//! Banc de la phase 102 : 20 000 chemins dans une ville de 1 km × 1 km.
//!
//! `cargo run --release -p se_nav --example banc_chemins [chemins]`
//!
//! Deux charges : trajets au hasard dans toute la ville, et foule (400 points de départ,
//! 50 lieux d'intérêt). Pour chacune : A* complet (avant la phase), puis HPA* + cache de
//! corridors. Sortie JSON : µs par chemin, chemins par seconde, part d'un tick à 20 Hz
//! pour tenir 20 000 chemins par minute.

use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use glam::Vec2;
use se_nav::{FlatGround, Footprint, NavConfig, NavMesh, Rng};

const HALF: f32 = 500.0;

fn city() -> Result<NavMesh> {
    let mut obstacles = Vec::new();
    let mut key = 0u64;
    let blocks = (2.0 * HALF / 40.0) as i32;
    for bx in 0..blocks {
        for bz in 0..blocks {
            if (bx * 7 + bz * 3) % 13 == 0 {
                continue; // places
            }
            let c = Vec2::new(
                -HALF + 20.0 + bx as f32 * 40.0,
                -HALF + 20.0 + bz as f32 * 40.0,
            );
            obstacles.push((key, Footprint::rect(c, Vec2::splat(14.0))));
            key += 1;
        }
    }
    let mut rng = Rng::new(42);
    for _ in 0..3000 {
        let c = Vec2::new(rng.range(-HALF, HALF), rng.range(-HALF, HALF));
        obstacles.push((key, Footprint::rect(c, Vec2::splat(rng.range(0.3, 1.2)))));
        key += 1;
    }
    let config = NavConfig {
        min: [-HALF, -HALF],
        max: [HALF, HALF],
        ..NavConfig::default()
    };
    Ok(NavMesh::build(
        config,
        Arc::new(FlatGround::default()),
        obstacles,
    )?)
}

fn walkable_point(mesh: &NavMesh, rng: &mut Rng) -> Vec2 {
    loop {
        let p = Vec2::new(rng.range(-HALF, HALF), rng.range(-HALF, HALF));
        if mesh.is_walkable(p) {
            return p;
        }
    }
}

fn run(mesh: &NavMesh, requests: &[(Vec2, Vec2)], direct: bool) -> (f64, usize) {
    let t = Instant::now();
    let mut ok = 0;
    for (a, b) in requests {
        let r = if direct {
            mesh.find_path_direct(*a, *b)
        } else {
            mesh.find_path(*a, *b)
        };
        ok += usize::from(r.is_ok());
    }
    (t.elapsed().as_secs_f64(), ok)
}

fn main() -> Result<()> {
    let n: usize = std::env::args().nth(1).map_or(Ok(20_000), |a| a.parse())?;
    let t = Instant::now();
    let mesh = city()?;
    let build_ms = t.elapsed().as_secs_f64() * 1e3;
    let mut rng = Rng::new(1);
    let random: Vec<(Vec2, Vec2)> = (0..n)
        .map(|_| {
            (
                walkable_point(&mesh, &mut rng),
                walkable_point(&mesh, &mut rng),
            )
        })
        .collect();
    let spawns: Vec<Vec2> = (0..400).map(|_| walkable_point(&mesh, &mut rng)).collect();
    let pois: Vec<Vec2> = (0..50).map(|_| walkable_point(&mesh, &mut rng)).collect();
    let crowd: Vec<(Vec2, Vec2)> = (0..n)
        .map(|i| {
            (
                spawns[(i * 7919) % spawns.len()],
                pois[(i * 31) % pois.len()],
            )
        })
        .collect();

    let mut out = Vec::new();
    for (name, requests) in [("hasard", &random), ("foule", &crowd)] {
        // Avant : un échantillon suffit (l'A* complet est lent).
        let sample = &requests[..requests.len().min(2000)];
        let (direct_s, direct_ok) = run(&mesh, sample, true);
        // Cache vide au départ de chaque charge.
        mesh.set_path_cache_capacity(0);
        mesh.set_path_cache_capacity(se_nav::DEFAULT_CORRIDOR_CACHE);
        let before = mesh.path_cache_stats();
        let (fast_s, fast_ok) = run(&mesh, requests, false);
        let after = mesh.path_cache_stats();
        let stats = se_nav::PathCacheStats {
            entries: after.entries,
            hits: after.hits - before.hits,
            misses: after.misses - before.misses,
            hierarchical: after.hierarchical - before.hierarchical,
            hierarchy_builds: after.hierarchy_builds - before.hierarchy_builds,
        };
        let direct_us = direct_s * 1e6 / sample.len() as f64;
        let fast_us = fast_s * 1e6 / requests.len() as f64;
        // 20 000 chemins par minute = 333 par seconde = 16,7 par tick à 20 Hz.
        let tick_ms = fast_us * (20_000.0 / 60.0 / 20.0) / 1e3;
        out.push(format!(
            "{{\"charge\":\"{name}\",\"chemins\":{},\"trouves\":{fast_ok},\
             \"astar_complet_us\":{direct_us:.1},\"astar_complet_trouves\":\"{direct_ok}/{}\",\
             \"hpa_cache_us\":{fast_us:.1},\"acceleration\":{:.1},\
             \"chemins_par_seconde\":{:.0},\"ms_par_tick_pour_20000_par_minute\":{tick_ms:.3},\
             \"cache\":{}}}",
            requests.len(),
            sample.len(),
            direct_us / fast_us.max(1e-9),
            1e6 / fast_us.max(1e-9),
            serde_json::to_string(&stats)?,
        ));
    }
    let s = mesh.stats();
    println!(
        "{{\"ville_m\":{},\"cellules\":{},\"regions\":{},\"tuiles\":{},\"construction_ms\":{build_ms:.0},\"charges\":[{}]}}",
        2.0 * HALF,
        s.cells,
        s.regions,
        s.tiles,
        out.join(",")
    );
    Ok(())
}
