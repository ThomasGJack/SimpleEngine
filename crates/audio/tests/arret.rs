//! Fin d'une partie, pause et changement de scène : ce qui doit se taire se tait.

#![allow(clippy::unwrap_used)]

use se_audio::{AudioEngine, Bus};

const RATE: u32 = 48_000;

/// Dix secondes de son : bien plus long que chaque écoute.
fn long_sound(audio: &mut AudioEngine, bus: Bus) {
    let samples: Vec<f32> = (0..10 * RATE)
        .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin() * 0.5)
        .collect();
    audio.play_pcm(bus, &samples, RATE).unwrap();
}

/// Crête entendue pendant environ une demi-seconde, une fois les fondus passés.
fn peak(audio: &mut AudioEngine) -> f32 {
    audio.render_silent(200);
    let mut peak = 0.0_f32;
    audio.render_offline(200, |block| {
        peak = block.iter().fold(peak, |p, s| p.max(s.abs()));
    });
    peak
}

#[test]
fn stopped_sounds_are_silent() {
    let mut audio = AudioEngine::new_silent().unwrap();
    long_sound(&mut audio, Bus::Effects);
    long_sound(&mut audio, Bus::Ui);
    assert!(peak(&mut audio) > 0.1);
    audio.stop_sounds(Some(Bus::Ui), 0.0);
    assert!(peak(&mut audio) > 0.1, "le bus gardé continue");
    audio.stop_sounds(None, 0.0);
    assert!(peak(&mut audio) < 1e-4);
}

#[test]
fn a_pause_holds_sounds_and_a_stop_during_it_ends_them() {
    let mut audio = AudioEngine::new_silent().unwrap();
    long_sound(&mut audio, Bus::Effects);
    assert!(peak(&mut audio) > 0.1);
    audio.set_paused(true);
    assert!(peak(&mut audio) < 1e-4);
    audio.set_paused(false);
    assert!(peak(&mut audio) > 0.1, "le son reprend");
    audio.set_paused(true);
    peak(&mut audio);
    audio.set_paused(false);
    audio.stop_sounds(None, 0.0);
    assert!(peak(&mut audio) < 1e-4);
}
