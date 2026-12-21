//! Voix synthétiques (sinus) pour les bots et les tests.

use crate::codec::{FRAME_SAMPLES, SAMPLE_RATE};

/// `count` échantillons d'un sinus de `freq` Hz et d'amplitude `amplitude`, à partir de
/// l'échantillon n° `start` (continuité d'une trame à l'autre).
#[must_use]
pub fn tone(freq: f32, amplitude: f32, start: u64, count: usize) -> Vec<f32> {
    let rate = f64::from(SAMPLE_RATE);
    (0..count as u64)
        .map(|i| {
            let t = (start + i) as f64 / rate;
            (amplitude as f64 * (std::f64::consts::TAU * f64::from(freq) * t).sin()) as f32
        })
        .collect()
}

/// Trame n° `seq` d'un sinus (voix d'un bot).
#[must_use]
pub fn tone_frame(freq: f32, amplitude: f32, seq: u64) -> Vec<f32> {
    tone(freq, amplitude, seq * FRAME_SAMPLES as u64, FRAME_SAMPLES)
}

/// Fréquence de la voix synthétique du bot `id` (entre 180 et 620 Hz, distincte par bot).
#[must_use]
pub fn bot_pitch(id: u32) -> f32 {
    180.0 + (id.wrapping_mul(37) % 45) as f32 * 10.0
}
