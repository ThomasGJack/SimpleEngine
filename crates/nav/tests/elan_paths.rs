//! Phase 102 (Élan 5) : chemins hiérarchiques (HPA*), cache de corridors partagés.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use glam::Vec2;
use se_nav::{FlatGround, Footprint, NavConfig, NavMesh, Rng};

/// Quartier de 300 m : îlots de 24 m séparés par des rues de 8 m, et des obstacles épars.
fn city() -> NavMesh {
    let mut obstacles = Vec::new();
    let mut key = 0u64;
    for bx in 0..9 {
        for bz in 0..9 {
            // Quelques îlots manquants : places et raccourcis.
            if (bx * 7 + bz * 3) % 11 == 0 {
                continue;
            }
            let c = Vec2::new(
                -150.0 + 16.0 + bx as f32 * 32.0,
                -150.0 + 16.0 + bz as f32 * 32.0,
            );
            obstacles.push((key, Footprint::rect(c, Vec2::splat(12.0))));
            key += 1;
        }
    }
    let mut rng = Rng::new(7);
    for _ in 0..150 {
        let c = Vec2::new(rng.range(-148.0, 148.0), rng.range(-148.0, 148.0));
        obstacles.push((key, Footprint::rect(c, Vec2::splat(rng.range(0.3, 1.0)))));
        key += 1;
    }
    let config = NavConfig {
        min: [-150.0, -150.0],
        max: [150.0, 150.0],
        ..NavConfig::default()
    };
    NavMesh::build(config, Arc::new(FlatGround::default()), obstacles).unwrap()
}

fn pairs(mesh: &NavMesh, n: usize, seed: u64) -> Vec<(Vec2, Vec2)> {
    let mut rng = Rng::new(seed);
    let mut out = Vec::new();
    while out.len() < n {
        let a = Vec2::new(rng.range(-148.0, 148.0), rng.range(-148.0, 148.0));
        let b = Vec2::new(rng.range(-148.0, 148.0), rng.range(-148.0, 148.0));
        if mesh.is_walkable(a) && mesh.is_walkable(b) {
            out.push((a, b));
        }
    }
    out
}

#[test]
fn hierarchical_paths_are_valid_and_close_to_full_astar() {
    let mesh = city();
    let mut ratio_sum = 0.0;
    let mut n = 0;
    for (a, b) in pairs(&mesh, 150, 1) {
        let fast = mesh.find_path(a, b);
        let full = mesh.find_path_direct(a, b);
        assert_eq!(fast.is_ok(), full.is_ok(), "{a} → {b}");
        let (Ok(fast), Ok(full)) = (fast, full) else {
            continue;
        };
        for w in fast.points.windows(2) {
            assert!(
                mesh.segment_walkable(w[0], w[1]),
                "{a} → {b} : {:?}",
                fast.points
            );
        }
        let ratio = fast.length() / full.length().max(0.01);
        assert!(
            ratio < 1.35,
            "{a} → {b} : {} m contre {} m",
            fast.length(),
            full.length()
        );
        ratio_sum += ratio;
        n += 1;
    }
    let mean = ratio_sum / f64::from(n).max(1.0) as f32;
    println!("longueur moyenne : {mean:.3} × l'A* complet sur {n} chemins");
    assert!(mean < 1.06, "{mean}");
    assert!(
        mesh.path_cache_stats().hierarchical > 50,
        "{:?}",
        mesh.path_cache_stats()
    );
    assert_eq!(mesh.path_cache_stats().hierarchy_builds, 1);
}

#[test]
fn shared_corridors_are_reused_and_dropped_when_mesh_changes() {
    let mut mesh = city();
    let goal = Vec2::new(138.0, 138.0);
    // Vingt PNJ partis de la même place vers le même but.
    let starts: Vec<Vec2> = (0..20)
        .map(|i| Vec2::new(-118.0 + (i % 2) as f32 * 0.1, -118.0))
        .collect();
    let routes: Vec<_> = starts
        .iter()
        .map(|s| mesh.find_path(*s, goal).unwrap())
        .collect();
    let stats = mesh.path_cache_stats();
    assert!(stats.hits >= 18, "{stats:?}");
    assert!(stats.misses <= 2, "{stats:?}");
    // Chaque route part bien de son propre point.
    assert_eq!(routes[1].points[0], starts[1]);
    // Un obstacle change : cache et hiérarchie jetés, nouveaux chemins valides.
    let blocker = routes[0].points[routes[0].points.len() / 2];
    mesh.update_obstacles([(9999, Some(Footprint::rect(blocker, Vec2::splat(3.0))))]);
    assert_eq!(mesh.path_cache_stats().entries, 0);
    let again = mesh.find_path(starts[0], goal).unwrap();
    for w in again.points.windows(2) {
        assert!(mesh.segment_walkable(w[0], w[1]));
    }
    // Pas de cache : même résultat.
    mesh.set_path_cache_capacity(0);
    assert_eq!(mesh.find_path(starts[0], goal).unwrap(), again);
}

#[test]
fn results_do_not_depend_on_request_order_or_threads() {
    let mesh = city();
    let requests = pairs(&mesh, 300, 3);
    let sequential: Vec<_> = requests
        .iter()
        .map(|(a, b)| mesh.find_path(*a, *b).ok())
        .collect();
    // Autre navmesh identique, demandes dans un autre ordre sur 4 fils.
    let other = city();
    let mut parallel = vec![None; requests.len()];
    std::thread::scope(|s| {
        let chunks: Vec<_> = (0..4)
            .map(|t| {
                let (other, requests) = (&other, &requests);
                s.spawn(move || {
                    (0..requests.len())
                        .rev()
                        .filter(|i| i % 4 == t)
                        .map(|i| (i, other.find_path(requests[i].0, requests[i].1).ok()))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        for h in chunks {
            for (i, r) in h.join().unwrap() {
                parallel[i] = r;
            }
        }
    });
    assert_eq!(sequential, parallel);
}
