//! Validation phase 27 : traverser 16 km² (4 km × 4 km) sans écran de chargement ni saccade.
//!
//! Monde : 32 × 32 tuiles de 125 m (release : 300 entités par tuile = 307 200 entités ;
//! debug : 40 par tuile). Une source de streaming traverse la carte en diagonale à 30 m/s
//! (véhicule), simulée à 60 images/s. Le temps réel est accéléré (×4 par défaut, variable
//! `SE_WORLD_SPEEDUP`) : les fils de chargement ont 4 fois moins de temps qu'en vrai, le test
//! est donc plus dur que la réalité (équivaut à 120 m/s).
//!
//! Vérifie :
//! 1. la tuile sous la source et ses 8 voisines sont toujours chargées quand on y arrive
//!    (aucun trou = aucun écran de chargement nécessaire) ;
//! 2. le coût du streaming sur le fil principal par image : max < 4 ms et p99 < 2 ms
//!    (seuils vérifiés en release seulement) ;
//! 3. mémoire bornée : entités chargées ≤ plafond.
//!
//! La machine de test est partagée (4 cœurs, d'autres compilations en parallèle) : une image
//! peut être retardée parce que l'OS a donné le cœur à un autre processus. En release, la
//! traversée complète est donc refaite jusqu'à `SE_WORLD_ATTEMPTS` fois (3 par défaut) si
//! seul le seuil de temps échoue ; chaque tentative est affichée. Les autres critères
//! (aucun trou, mémoire bornée, aucune erreur) doivent tenir à **chaque** tentative.
//!
//! `cargo test --release -p se_world --test traverse -- --nocapture`

#![allow(clippy::unwrap_used)]

mod common;

use std::time::{Duration, Instant};

use glam::Vec2;
use se_world::{CellKey, CellState, StreamingConfig, TileCoord, WorldStreamer, render_preview};

const TILE: f32 = 125.0;
const TILES: i32 = 32;
const SPEED: f32 = 30.0;
const FPS: f32 = 60.0;

struct Timing {
    max_ms: f64,
    p99_ms: f64,
}

#[test]
fn traverse_16_km2_without_loading_screen() {
    let release = !cfg!(debug_assertions);
    let attempts: u32 = std::env::var("SE_WORLD_ATTEMPTS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(3)
        .max(1);
    let mut results = Vec::new();
    for attempt in 1..=attempts {
        println!("— tentative {attempt}/{attempts} —");
        let t = traverse_once(attempt == 1);
        let ok = t.max_ms < 4.0 && t.p99_ms < 2.0;
        results.push((t.max_ms, t.p99_ms));
        if !release || ok {
            break;
        }
        println!("seuil de temps dépassé (machine partagée ?) : nouvelle traversée");
    }
    println!("tentatives (max ms, p99 ms) : {results:?}");
    if release {
        let (max_ms, p99) = *results.last().unwrap();
        assert!(
            max_ms < 4.0,
            "saccade : image à {max_ms:.3} ms (≥ 4 ms) à chaque tentative : {results:?}"
        );
        assert!(
            p99 < 2.0,
            "p99 {p99:.3} ms ≥ 2 ms à chaque tentative : {results:?}"
        );
    } else {
        println!("(debug : seuils de temps non vérifiés)");
    }
}

fn traverse_once(capture: bool) -> Timing {
    let release = !cfg!(debug_assertions);
    let per_tile = if release { 300 } else { 40 };
    let speedup: f32 = std::env::var("SE_WORLD_SPEEDUP")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(4.0);

    let dir = common::temp_dir("traverse");
    let t0 = Instant::now();
    let path = common::write_big_world(&dir, "continent", TILES, TILES, TILE, per_tile);
    let total = u64::from(per_tile) * (TILES * TILES) as u64;
    println!(
        "monde généré : {TILES}×{TILES} tuiles de {TILE} m = {:.0} km², {total} entités, en {:.1} s",
        (TILES as f32 * TILE / 1000.0).powi(2),
        t0.elapsed().as_secs_f32()
    );

    let registry = common::registry();
    let mut world = common::world();
    let config = StreamingConfig {
        load_radius: 300.0,
        unload_margin: 125.0,
        lookahead_secs: 3.0,
        frame_budget_us: 1_000,
        workers: 2,
        max_in_flight: 6,
        max_loaded_entities: 90 * per_tile as usize,
    };
    let cap = config.max_loaded_entities;
    let mut streamer = WorldStreamer::new(&registry, config);
    let map = streamer.open_map(&mut world, &path).unwrap();

    let start = Vec2::new(60.0, 230.0);
    let end = Vec2::new(TILES as f32 * TILE - 60.0, TILES as f32 * TILE - 330.0);
    streamer.set_source("joueur", map, 0, start, None).unwrap();
    // Chargement initial (arrivée en jeu) : seul moment où l'on peut attendre.
    let t0 = Instant::now();
    assert!(streamer.flush(&mut world, Duration::from_secs(60)));
    println!(
        "chargement initial : {} entités en {:.2} s",
        streamer.loaded_entities(),
        t0.elapsed().as_secs_f32()
    );
    streamer.reset_stats();

    let dt = 1.0 / FPS;
    let frame_wall = Duration::from_secs_f32(dt / speedup);
    let dir_v = (end - start).normalize();
    let velocity = dir_v * SPEED;
    let mut pos = start;
    let mut current = TileCoord::containing(pos, TILE);
    let mut times: Vec<u64> = Vec::new();
    let mut tiles_entered = 0;
    let mut missing_on_arrival = Vec::new();
    let mut max_loaded = 0;
    let mut spawned = 0usize;
    let mut half_capture = None;
    let wall = Instant::now();
    let mut next_frame = Instant::now();
    let length = start.distance(end);
    let mut travelled = 0.0;
    while travelled < length {
        pos += velocity * dt;
        travelled += SPEED * dt;
        streamer
            .set_source("joueur", map, 0, pos, Some(velocity))
            .unwrap();
        let stats = streamer.update(&mut world, dt);
        times.push(stats.micros);
        spawned += stats.spawned;
        max_loaded = max_loaded.max(streamer.loaded_entities());

        let tile = TileCoord::containing(pos, TILE);
        if tile != current {
            current = tile;
            tiles_entered += 1;
            for dx in -1..=1 {
                for dz in -1..=1 {
                    let c = TileCoord::new(tile.x + dx, tile.z + dz);
                    if !(0..TILES).contains(&c.x) || !(0..TILES).contains(&c.z) {
                        continue;
                    }
                    let state = streamer.cell_state(map, 0, CellKey::Tile(c));
                    if state != CellState::Loaded {
                        missing_on_arrival.push((c, state, travelled));
                    }
                }
            }
        }
        if half_capture.is_none() && travelled >= length * 0.55 {
            half_capture = Some(render_preview(&streamer, map, 0, 768).unwrap());
        }
        next_frame += frame_wall;
        let now = Instant::now();
        if next_frame > now {
            std::thread::sleep(next_frame - now);
        } else {
            next_frame = now;
        }
    }
    let wall = wall.elapsed();

    let mut sorted = times.clone();
    sorted.sort_unstable();
    let p = |q: f64| {
        sorted[((sorted.len() as f64 * q).ceil() as usize).clamp(1, sorted.len()) - 1] as f64
            / 1000.0
    };
    let max_ms = *sorted.last().unwrap() as f64 / 1000.0;
    let avg_ms = times.iter().sum::<u64>() as f64 / times.len() as f64 / 1000.0;
    let status = streamer.status();
    println!(
        "traversée : {:.2} km en diagonale à {SPEED} m/s, {} images à {FPS} i/s (temps réel ×{speedup}, {:.1} s)",
        length / 1000.0,
        times.len(),
        wall.as_secs_f32()
    );
    println!(
        "fil principal par image : moyenne {avg_ms:.3} ms, p50 {:.3} ms, p99 {:.3} ms, max {max_ms:.3} ms",
        p(0.5),
        p(0.99)
    );
    println!(
        "tuiles traversées : {tiles_entered}, voisinages incomplets à l'arrivée : {}, trous (images sur tuile non chargée) : {}",
        missing_on_arrival.len(),
        streamer.holes()
    );
    println!(
        "entités créées pendant la traversée : {spawned}, chargées au plus : {max_loaded} (plafond {cap}, monde {total}), lecture moyenne d'une tuile en arrière-plan : {:.2} ms",
        status.avg_background_ms
    );
    assert!(status.errors.is_empty(), "erreurs : {:?}", status.errors);
    assert!(
        missing_on_arrival.is_empty(),
        "tuiles pas prêtes à l'arrivée : {:?}",
        &missing_on_arrival[..missing_on_arrival.len().min(10)]
    );
    assert_eq!(
        streamer.holes(),
        0,
        "la source est passée sur une tuile non chargée"
    );
    assert!(
        max_loaded <= cap,
        "mémoire non bornée : {max_loaded} > {cap}"
    );
    assert!(
        spawned as u64 > total / 20,
        "trop peu d'entités streamées : {spawned}"
    );
    if capture && let Some(png) = half_capture {
        common::publish_capture("phase27_traversee.png", &png);
    }
    let _ = std::fs::remove_dir_all(&dir);
    Timing {
        max_ms,
        p99_ms: p(0.99),
    }
}
