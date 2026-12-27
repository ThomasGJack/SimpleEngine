//! Phase 219 : dix moteurs proches, tous différents et avec leur échappement complet, coûtent
//! moins d'une milliseconde de processeur par image.

#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use glam::Vec3;
use se_audio::{AudioEngine, EngineDrive, Listener, Listening, SpatialAudio};
use se_ecs::Transform3d;
use se_ecs::world::World;
use se_vehicle::block::{BLOCKS, block};

const RATE: f32 = 48_000.0;
/// Images par seconde du jeu mesuré : le fil du son calcule la même durée de son qu'elle montre.
const FPS: f32 = 60.0;
/// Morceau de son calculé d'un coup.
const CHUNK: usize = 128;

/// Coût moyen par image (ms) : préparation sur le fil du jeu, calcul du son.
fn cost(count: usize, first: usize, images: usize) -> [f32; 2] {
    let mut audio = AudioEngine::new_silent().unwrap();
    audio.set_listening(Listening::Speakers);
    let mut spatial = SpatialAudio::new();
    spatial.listen_from(Some(Listener::new(Vec3::ZERO, Vec3::X)));
    let mut world = World::new();
    for i in 0..count {
        let design = block(BLOCKS[(first + i) % BLOCKS.len()].0).unwrap().engine;
        let drive = EngineDrive {
            rpm: 0.7 * design.redline_rpm,
            load: 0.9,
            speed: 5.0,
            ..EngineDrive::idle(Arc::new(design))
        };
        // Entre trois et six mètres : tous proches, tous audibles.
        let (turn, away) = (i as f32 * 2.4, 3.0 + 3.0 * i as f32 / count as f32);
        let at = Vec3::new(turn.cos() * away, 0.0, turn.sin() * away);
        world.spawn((drive, Transform3d::at(at.as_dvec3())));
    }
    let (mut game, mut sound, mut left, mut peak) = (0.0, 0.0, 0.0, 0.0_f32);
    // Une seconde de mise en route, hors de la mesure.
    let warm = FPS as usize;
    for image in 0..warm + images {
        let start = Instant::now();
        let report = spatial.sync(&mut world, &mut audio, Path::new("."), 1.0 / FPS);
        let prepared = start.elapsed().as_secs_f32();
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        left += RATE / FPS;
        let chunks = (left / CHUNK as f32) as usize;
        left -= (chunks * CHUNK) as f32;
        let start = Instant::now();
        audio.render_offline(chunks, |s| {
            peak = s.iter().fold(peak, |p, v| p.max(v.abs()))
        });
        let computed = start.elapsed().as_secs_f32();
        if image >= warm {
            game += prepared;
            sound += computed;
        }
    }
    assert!(count == 0 || peak > 0.01, "les moteurs se taisent : {peak}");
    [game, sound].map(|s| s * 1000.0 / images as f32)
}

/// Mesure : `cargo test -p se_vehicle --release --test moteurs_proches -- --ignored --nocapture`.
#[test]
#[ignore = "mesure, à lancer en version optimisée sur une machine au repos"]
fn ten_close_engines_cost_less_than_a_millisecond() {
    let mut worst = 0.0_f32;
    for (count, first) in [(0, 0), (1, 0), (10, 0), (10, 9)] {
        let [game, sound] = cost(count, first, 600);
        println!(
            "{count} moteurs dès « {} » : {:.3} ms par image (jeu {game:.3}, son {sound:.3})",
            BLOCKS[first].0,
            game + sound
        );
        worst = worst.max(game + sound);
    }
    assert!(worst < 1.0, "{worst:.3} ms par image, limite 1 ms");
}

/// Les mêmes moteurs, quelques images : ils jouent tous et rien ne se plaint.
#[test]
fn every_ready_block_plays_among_others() {
    for first in [0, 9] {
        cost(10, first, 6);
    }
}
