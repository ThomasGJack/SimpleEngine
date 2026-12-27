//! Mesures d'un avertisseur, et un essai à écouter.

use serde::Serialize;

use super::design::Horn;
use super::synth::{HornSynth, RATE};

/// Harmoniques mesurés.
const HARMONICS: usize = 12;
/// Niveau (dB) d'une rue calme : en dessous, on ne l'entend plus.
const STREET_DB: f32 = 45.0;

/// Ce qu'on mesure dans le son d'un avertisseur.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HornCheck {
    /// Pour chaque note : hauteur demandée et hauteur trouvée dans le son (Hz).
    pub notes: Vec<[f32; 2]>,
    /// Niveau à deux mètres (dB).
    pub level_db: f32,
    /// Distance (m) à laquelle il se perd dans le bruit d'une rue calme, sans obstacle.
    pub carries_m: f32,
    /// Harmoniques de la première note, en dB par rapport au plus fort : c'est le timbre.
    pub harmonics_db: Vec<f32>,
}

/// Amplitude de `x` autour de `hz` : la note tremble un peu.
fn around(x: &[f32], hz: f64) -> f64 {
    let mut power = 0.0;
    for d in -3..=3 {
        let step = std::f64::consts::TAU * (hz + f64::from(d) * 2.0) / RATE;
        let (mut re, mut im) = (0.0, 0.0);
        for (i, v) in x.iter().enumerate() {
            // Fenêtre de Hann : une note forte ne déborde pas sur ses voisines.
            let window = (std::f64::consts::PI * i as f64 / x.len() as f64)
                .sin()
                .powi(2);
            let (sin, cos) = (step * i as f64).sin_cos();
            re += f64::from(*v) * window * cos;
            im += f64::from(*v) * window * sin;
        }
        power += re * re + im * im;
    }
    power.sqrt()
}

/// Mesure `horn` : notes, niveau, portée, timbre.
#[must_use]
pub fn check_horn(horn: &Horn) -> HornCheck {
    let horn = horn.safe();
    let mut synth = HornSynth::new(&horn);
    let heard = synth.heard().to_vec();
    let level_db = synth.level_db() + 20.0 * horn.volume.max(1e-3).log10();
    synth.hold(true);
    for _ in 0..(0.4 * RATE) as usize {
        synth.sample();
    }
    let x: Vec<f32> = (0..(0.25 * RATE) as usize)
        .map(|_| synth.sample())
        .collect();
    let first = f64::from(heard.first().copied().unwrap_or(420.0));
    let levels: Vec<f64> = (1..=HARMONICS)
        .map(|n| around(&x, first * n as f64))
        .collect();
    let top = levels.iter().fold(1e-12_f64, |m, v| m.max(*v));
    HornCheck {
        notes: horn
            .notes
            .iter()
            .map(|n| n.hz)
            .zip(heard)
            .map(|(asked, heard)| [asked, heard])
            .collect(),
        level_db,
        carries_m: 2.0 * 10.0_f32.powf((level_db - STREET_DB) / 20.0),
        harmonics_db: levels
            .iter()
            .map(|v| (20.0 * (v / top).max(1e-4).log10()) as f32)
            .collect(),
    }
}

/// Un essai : deux coups brefs, puis un long, jusqu'au bout de la traîne. 48 kHz, une voie.
#[must_use]
pub fn demo_horn(horn: &Horn) -> Vec<f32> {
    let horn = horn.safe();
    let mut synth = HornSynth::new(&horn);
    synth.set_volume(horn.volume);
    let tail = 0.5 + horn.tail.min(4.0);
    let mut out = Vec::new();
    for (held, secs) in [
        (true, 0.18),
        (false, 0.22),
        (true, 0.18),
        (false, 0.9),
        (true, 1.8),
        (false, tail),
    ] {
        synth.hold(held);
        out.extend((0..(f64::from(secs) * RATE) as usize).map(|_| synth.sample()));
    }
    let peak = out.iter().fold(0.0_f32, |m, v| m.max(v.abs()));
    if peak > 0.98 {
        out.iter_mut().for_each(|v| *v *= 0.98 / peak);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_check_says_what_is_heard() {
        let car = check_horn(&Horn::preset("petite_voiture").unwrap());
        assert!((car.notes[0][1] / car.notes[0][0] - 1.0).abs() < 0.03);
        assert!(car.carries_m > 500.0, "{car:?}");
        assert_eq!(car.harmonics_db.len(), HARMONICS);
        assert!(car.harmonics_db.contains(&0.0));
        let x = demo_horn(&Horn::preset("voiture").unwrap());
        assert!(x.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        let end = x[x.len() - 2_000..]
            .iter()
            .fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!(end < 0.01, "{end}");
    }
}
