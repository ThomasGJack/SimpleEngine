//! Banc de la phase 102 : 200 sons spatiaux simultanés pendant 10 s (60 images/s).
//!
//! `cargo run --release -p se_audio --example banc_voix [sons] [plafond]`
//!
//! Le moteur muet calcule vraiment le mixage (comme une carte son) : on mesure le temps
//! de mixage et de mise à jour par image (budget : un quart du temps réel), avec le plafond de voix réelles (48 par défaut)
//! puis sans plafond (toutes les voix mixées). Sortie JSON.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::Result;
use se_audio::{AudioEngine, Bus, Hearing};

fn hearing(distance: f32, pan: f32) -> Hearing {
    Hearing {
        distance,
        gain: (1.0 - distance / 80.0).clamp(0.0, 1.0).powi(2),
        pan,
        obstacles: 0,
        transmission: 1.0,
        cutoff_hz: 20_000.0 - distance * 150.0,
        reverb_send: 0.2,
        ..Hearing::default()
    }
}

/// Une image à 60 Hz (ms) : le mixage doit en prendre moins du quart.
const FRAME_MS: f64 = 1000.0 / 60.0;

struct Run {
    frame_ms: f64,
    /// Part du jeu : ce qu'on entend de chaque source, envoyé au fil audio.
    update_ms: f64,
    worst_ms: f64,
    real: usize,
    revived: u64,
}

fn run(sounds: usize, max_real: usize, frames: usize) -> Result<Run> {
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/audio");
    let clips = ["radio.ogg", "bounce.ogg", "wall.ogg", "score.ogg"];
    let mut audio = AudioEngine::new_silent()?;
    audio.set_max_real_voices(max_real);
    // Sources réparties sur un disque de 60 m.
    let positions: Vec<(f32, f32)> = (0..sounds)
        .map(|i| {
            let a = i as f32 * 2.399_963;
            let r = 60.0 * ((i as f32 + 0.5) / sounds as f32).sqrt();
            (a.cos() * r, a.sin() * r)
        })
        .collect();
    let mut ids = Vec::with_capacity(sounds);
    for (i, (x, z)) in positions.iter().enumerate() {
        let d = (x * x + z * z).sqrt();
        ids.push(audio.play_spatial(
            Bus::Effects,
            assets.join(clips[i % clips.len()]),
            true,
            &hearing(d, (x / d.max(1.0)).clamp(-1.0, 1.0)),
        )?);
    }
    let (mut total, mut worst, mut update) = (0.0f64, 0.0f64, 0.0f64);
    let mut real = 0;
    for f in 0..frames {
        // L'auditeur traverse la scène.
        let lx = -50.0 + 100.0 * f as f32 / frames as f32;
        let t = Instant::now();
        for (id, (x, z)) in ids.iter().zip(&positions) {
            let (dx, dz) = (x - lx, *z);
            let d = (dx * dx + dz * dz).sqrt();
            audio.update_voice(*id, &hearing(d, (dx / d.max(1.0)).clamp(-1.0, 1.0)));
        }
        audio.rebalance(1.0 / 60.0);
        update += t.elapsed().as_secs_f64() * 1e3;
        // 1/60 s de son à 48 kHz ≈ 6 blocs de 128 images.
        audio.render_silent(6);
        let ms = t.elapsed().as_secs_f64() * 1e3;
        total += ms;
        worst = worst.max(ms);
        real = real.max(audio.voice_stats().real);
    }
    Ok(Run {
        frame_ms: total / frames as f64,
        update_ms: update / frames as f64,
        worst_ms: worst,
        real,
        revived: audio.voice_stats().revived,
    })
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let sounds: usize = args.next().map_or(Ok(200), |a| a.parse())?;
    let cap: usize = args
        .next()
        .map_or(Ok(se_audio::DEFAULT_MAX_REAL_VOICES), |a| a.parse())?;
    let frames = 600;
    let capped = run(sounds, cap, frames)?;
    let all = run(sounds, sounds, frames)?;
    println!(
        "{{\"sons\":{sounds},\"images\":{frames},\
         \"plafond\":{{\"voix_reelles\":{cap},\"max_reelles\":{},\"ms_par_image\":{:.3},\"dont_mise_a_jour\":{:.3},\"pire_ms\":{:.3},\"reprises\":{}}},\
         \"sans_plafond\":{{\"max_reelles\":{},\"ms_par_image\":{:.3},\"pire_ms\":{:.3}}},\
         \"gain\":{:.2},\"part_temps_reel\":{:.3},\"budget_part\":0.25,\"tient_le_budget\":{}}}",
        capped.real,
        capped.frame_ms,
        capped.update_ms,
        capped.worst_ms,
        capped.revived,
        all.real,
        all.frame_ms,
        all.worst_ms,
        all.frame_ms / capped.frame_ms.max(1e-9),
        capped.frame_ms / FRAME_MS,
        capped.frame_ms / FRAME_MS <= 0.25,
    );
    Ok(())
}
