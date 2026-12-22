//! **Validation de la phase 36** : 100 bots parlent en même temps ; le son baisse avec la
//! distance (et s'éteint au-delà du rayon) ; la radio s'entend à pleine voix partout.
//! Coût du routage par tick et débit voix par auditeur mesurés.
//!
//! `cargo test --release -p se_voice --test hundred_bots -- --nocapture`

#![allow(clippy::unwrap_used)]

use std::cell::RefCell;

use glam::Vec2;
use se_voice::{
    BotVoices, FLAG_RADIO, UpFrame, VoiceConfig, VoiceMixer, VoiceMode, VoiceRouter, rms,
};

const TICK_HZ: u32 = 20;

thread_local! {
    static BOTS: RefCell<BotVoices> = RefCell::default();
}

/// Trames d'un tick de 50 ms (2 ou 3 trames de 20 ms selon le tick) pour chaque orateur.
fn tick_frames(tick: u64, speakers: &[u32], radio: &[u32]) -> Vec<(u32, UpFrame)> {
    let first = tick * 5 / 2;
    let last = (tick + 1) * 5 / 2;
    let mut out = Vec::new();
    for seq in first..last {
        for id in speakers {
            // Voix installée : la mise en route du codec n'est pas ce que l'on mesure.
            let audio = BOTS.with_borrow_mut(|b| {
                b.frame(*id, 0).unwrap();
                b.frame(*id, seq + 50).unwrap()
            });
            out.push((
                *id,
                UpFrame {
                    seq: seq as u16,
                    flags: if radio.contains(id) { FLAG_RADIO } else { 0 },
                    audio,
                },
            ));
        }
    }
    out
}

/// 100 bots sur un disque de 1 m autour de l'origine ; auditeurs sur l'axe X (ID 1000 + d).
fn crowd_and_listeners(distances: &[f32]) -> (Vec<u32>, Vec<(u32, Vec2)>) {
    let mut positions = Vec::new();
    let bots: Vec<u32> = (1..=100).collect();
    for id in &bots {
        let a = *id as f32 * 2.399_963; // angle d'or
        let r = (*id as f32 / 100.0).sqrt();
        positions.push((*id, Vec2::new(a.cos(), a.sin()) * r));
    }
    for (i, d) in distances.iter().enumerate() {
        positions.push((1000 + i as u32, Vec2::new(*d, 0.0)));
    }
    (bots, positions)
}

/// Niveau RMS mixé par auditeur après `ticks` ticks.
fn measure(
    config: VoiceConfig,
    distances: &[f32],
    ticks: u64,
) -> (Vec<f32>, Vec<usize>, VoiceRouter) {
    let (bots, mut positions) = crowd_and_listeners(distances);
    // Un auditeur radio à 5 km, même fréquence que le bot 1 qui parle à la radio.
    positions.push((5000, Vec2::new(5000.0, 0.0)));
    let mut router = VoiceRouter::new(config, TICK_HZ);
    router.set_radio(1, Some(101_500));
    router.set_radio(5000, Some(101_500));
    let mut mixers: Vec<VoiceMixer> = (0..=distances.len()).map(|_| VoiceMixer::new()).collect();
    let mut levels = vec![0.0f64; distances.len() + 1];
    let mut voices = vec![0usize; distances.len() + 1];
    for tick in 0..ticks {
        let frames = tick_frames(tick, &bots, &[1]);
        assert_eq!(frames.len() % 100, 0, "les 100 bots parlent à chaque trame");
        let out = router.route(&frames, &positions);
        for (listener, frame) in out {
            if listener < 1000 {
                continue; // les bots s'entendent aussi entre eux
            }
            let i = if listener == 5000 {
                distances.len()
            } else {
                (listener - 1000) as usize
            };
            if listener == 5000 {
                assert_eq!(frame.mode, VoiceMode::Radio);
                assert_eq!(frame.gain, 255, "radio à pleine voix à 5 km");
            }
            mixers[i].push(&frame).unwrap();
        }
        for (i, mixer) in mixers.iter_mut().enumerate() {
            voices[i] = voices[i].max(mixer.heard().len());
            let n = mixer.buffered();
            let mixed = mixer.mix(n);
            levels[i] += f64::from(rms(&mixed));
        }
    }
    let levels = levels.iter().map(|l| (*l / ticks as f64) as f32).collect();
    (levels, voices, router)
}

#[test]
fn hundred_bots_talking_level_drops_with_distance() {
    let distances: Vec<f32> = (0..=16).map(|i| i as f32 * 2.0).collect();
    for (label, max_streams) in [("toutes les voix", 100), ("limite par défaut (4 voix)", 4)] {
        let config = VoiceConfig {
            max_streams_per_listener: max_streams,
            ..VoiceConfig::default()
        };
        let radius = config.proximity_radius;
        let (levels, voices, router) = measure(config.clone(), &distances, 40);
        println!("--- 100 bots parlent ensemble, {label} (rayon {radius} m) ---");
        println!("distance (m) | gain théorique | voix entendues | niveau RMS mixé");
        for (i, d) in distances.iter().enumerate() {
            println!(
                "{d:>12.1} | {:>14.3} | {:>14} | {:>8.4}",
                config.gain_at(*d),
                voices[i],
                levels[i]
            );
        }
        let radio = levels[distances.len()];
        println!("radio à 5 km : niveau {radio:.4} (bot 1 seul, gain 1.0)");
        // Le niveau baisse avec la distance tant qu'on est dans le rayon (strictement quand
        // toutes les voix sont transmises ; avec la limite, les 4 plus proches peuvent être
        // toutes à plein volume tout près : 5 % de tolérance, phases des sinus).
        let tolerance = if max_streams == 100 { 1.0 } else { 1.05 };
        for i in 1..distances.len() {
            if distances[i] < radius - 1.0 {
                assert!(
                    levels[i] < levels[i - 1] * tolerance,
                    "{label} : niveau à {} m ({}) ≥ niveau à {} m ({})",
                    distances[i],
                    levels[i],
                    distances[i - 1],
                    levels[i - 1]
                );
            }
        }
        // Rien au-delà du rayon.
        for (i, d) in distances.iter().enumerate() {
            if *d >= radius + 1.0 {
                assert_eq!(levels[i], 0.0, "{label} : son à {d} m");
                assert_eq!(voices[i], 0);
            }
        }
        assert!(levels[0] > 10.0 * levels[distances.iter().position(|d| *d >= 20.0).unwrap()]);
        // Radio : pleine voix d'un seul orateur (≈ 0,3 / √2 après effet, loin de 0).
        assert!(radio > 0.1, "radio trop faible : {radio}");
        if max_streams == 100 {
            assert_eq!(voices[0], 100, "les 100 voix entendues de près");
        } else {
            assert!(voices.iter().all(|v| *v <= 4));
            assert!(router.stats().capped > 0);
        }
    }
}

#[test]
fn routing_cost_and_bandwidth_with_1000_listeners() {
    // 1000 participants sur 400 × 400 m (densité d'une ville), 100 parlent en même temps.
    let mut positions = Vec::new();
    let mut seed = 0x2545_f491_u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed % 40_000) as f32 / 100.0 - 200.0
    };
    for id in 1..=1000u32 {
        positions.push((id, Vec2::new(next(), next())));
    }
    // Les 100 orateurs sont regroupés au centre (place du marché) pour le pire cas.
    for p in positions.iter_mut().take(100) {
        p.1 *= 0.1;
    }
    let speakers: Vec<u32> = (1..=100).collect();
    let mut router = VoiceRouter::new(VoiceConfig::default(), TICK_HZ);
    let ticks = 200;
    let mut total_us = 0.0;
    for tick in 0..ticks {
        let frames = tick_frames(tick, &speakers, &[]);
        let begin = std::time::Instant::now();
        let out = router.route(&frames, &positions);
        total_us += begin.elapsed().as_secs_f64() * 1e6;
        assert!(!out.is_empty());
    }
    let s = router.stats().clone();
    let avg_ms = total_us / ticks as f64 / 1000.0;
    println!(
        "1000 participants, 100 orateurs : routage {avg_ms:.3} ms/tick en moyenne (max {:.3} ms), \
         {} trames sorties au dernier tick, {} voix écartées par la limite",
        s.route_us_max / 1000.0,
        s.frames_out,
        s.capped
    );
    println!(
        "débit voix par auditeur : moyenne {:.1} Ko/s, max {:.1} Ko/s (limite {} voix × 50 trames × 54 o)",
        s.bytes_per_listener_avg / 1000.0,
        s.bytes_per_listener_max / 1000.0,
        router.config().max_streams_per_listener
    );
    // Débit borné par la limite de voix : 4 × 50 × 54 o = 10,8 Ko/s.
    assert!(s.bytes_per_listener_max <= 4.0 * 50.0 * 54.0 + 1.0, "{s:?}");
    assert!(s.bytes_per_listener_max > 5_000.0, "{s:?}");
    if !cfg!(debug_assertions) {
        assert!(avg_ms < 5.0, "routage trop lent : {avg_ms} ms");
    }
}
