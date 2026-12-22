//! Bruit d'une explosion : son onde de choc entendue de loin, puis ses échos sur le terrain.

use std::f32::consts::E;

use super::strike::{Dice, QUIET, normalize};
use super::{RATE, Rendered};

/// Énergie d'un kilogramme de TNT (J).
const TNT: f32 = 4.6e6;
/// Loin de l'explosion, les lois de Kinney et Graham (1985) deviennent simples : la surpression
/// baisse comme la distance, `FAR_PRESSURE`·∛masse / distance (Pa), et la poussée dure
/// `FAR_DURATION`·∛masse (s).
const FAR_PRESSURE: f32 = 101_325.0 * 0.8274;
const FAR_DURATION: f32 = 4.21e-3;
/// Durées de poussée rendues (s) : du ballon qui éclate au camion d'explosifs.
const DURATIONS: [f32; 2] = [1e-4, 0.05];
/// Échos du sol et des obstacles : nombre, et niveau face à l'onde directe.
const ECHOES: usize = 400;
const ECHO_LEVEL: f32 = 0.16;

/// Côté du cube de TNT équivalent, en unités de masse : ∛(kg).
fn scale(energy: f32) -> f32 {
    (energy / TNT).max(0.0).cbrt()
}

/// Niveau d'une explosion de `energy` J (dB), ramené à 1 m depuis le lointain.
#[must_use]
pub fn blast_level(energy: f32) -> f32 {
    20.0 * (FAR_PRESSURE * scale(energy) / QUIET).max(1e-3).log10()
}

/// Durée de la poussée loin de l'explosion (s).
#[must_use]
pub fn blast_duration(energy: f32) -> f32 {
    FAR_DURATION * scale(energy)
}

/// Onde de Friedlander : montée d'un coup, chute, puis dépression.
fn friedlander(t: f32) -> f32 {
    (1.0 - t) * E.powf(-t)
}

/// Son d'une explosion de `energy` J. Plus elle est forte, plus l'onde est longue et grave.
#[must_use]
pub fn blast(energy: f32, seed: u32) -> Rendered {
    let rate = RATE as f32;
    let push = blast_duration(energy).clamp(DURATIONS[0], DURATIONS[1]) * rate;
    let wave: Vec<f32> = (0..(8.0 * push) as usize + 2)
        .map(|i| friedlander(i as f32 / push))
        .collect();
    // Une grande explosion porte plus loin : ses échos reviennent plus longtemps.
    let tail = (0.12 * push.sqrt() / 5.0).clamp(0.05, 0.6) * rate;
    let mut samples = vec![0.0_f32; (5.0 * tail) as usize + wave.len()];
    let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9) | 1);
    let mut add = |at: usize, gain: f32| {
        for (out, w) in samples[at..].iter_mut().zip(&wave) {
            *out += gain * w;
        }
    };
    add(0, 1.0);
    for _ in 0..ECHOES {
        let late = 5.0 * dice.next();
        add(
            (late * tail) as usize,
            ECHO_LEVEL * dice.signed() * E.powf(-late),
        );
    }
    let fade = (samples.len() / 4).min(2400);
    let start = samples.len() - fade;
    for (i, s) in samples[start..].iter_mut().enumerate() {
        *s *= 1.0 - i as f32 / fade as f32;
    }
    normalize(samples, blast_level(energy))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fréquence où se concentre l'énergie, par le taux de variation du signal (Hz).
    fn pitch(sound: &Rendered) -> f32 {
        let s = &sound.samples;
        let change: f32 = s.windows(2).skip(1).map(|w| (w[1] - w[0]).powi(2)).sum();
        let power: f32 = s.iter().map(|v| v * v).sum();
        (change / power).sqrt() * RATE as f32 / std::f32::consts::TAU
    }

    #[test]
    fn a_bigger_blast_is_louder_and_deeper() {
        let (bottle, truck) = (blast(3e5, 1), blast(4.6e8, 1));
        // ∛(énergie) : 1533 fois plus d'énergie, 21 dB de plus.
        assert!((truck.level - bottle.level - 21.2).abs() < 0.2);
        assert!(pitch(&truck) < 0.5 * pitch(&bottle));
        for sound in [&bottle, &truck] {
            let peak = sound.samples.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
            assert!((peak - 1.0).abs() < 1e-3);
            assert!(sound.samples.last().unwrap().abs() < 1e-2);
        }
    }

    #[test]
    fn no_energy_no_crash() {
        assert!(blast(0.0, 1).samples.iter().all(|s| s.is_finite()));
        assert!(blast_level(0.0).is_finite());
    }
}
