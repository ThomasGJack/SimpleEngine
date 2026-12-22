//! Souffle d'un gaz qui s'échappe : une fuite siffle, une grosse ouverture gronde.

use super::Rendered;
use super::body::HIGHEST;
use super::strike::{Partial, Scrape};

/// Vitesse du son dans l'air (m/s).
const SOUND: f64 = 343.0;
/// Part de la puissance du jet qui devient du son à la vitesse du son (Lighthill), et plafond
/// au-delà. Sous cette vitesse, elle suit la puissance 5 du nombre de Mach.
const EFFICIENCY: f64 = 1e-4;
const MOST_EFFICIENT: f64 = 5e-3;
/// Nombre de Strouhal du sommet du bruit : hauteur × diamètre / vitesse.
const STROUHAL: f64 = 0.2;
/// Forme large du bruit d'un jet : hauteur face au sommet, et part de pression.
const HAYSTACK: [(f32, f32); 5] = [(0.25, 0.35), (0.5, 0.7), (1.0, 1.0), (2.0, 0.8), (4.0, 0.5)];

/// Hauteur (Hz) et niveau (dB à 1 m) d'un jet : débit (kg/s), poussée (N) et diamètre de
/// l'ouverture (m). `None` : pas de jet.
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn jet_noise(mass_flow: f64, thrust: f64, diameter: f64) -> Option<(f32, f32)> {
    if !(mass_flow > 0.0 && thrust > 0.0 && diameter > 0.0) {
        return None;
    }
    // Vitesse du jet une fois détendu : la poussée compte aussi la pression à la sortie.
    let speed = thrust / mass_flow;
    let share = (EFFICIENCY * (speed / SOUND).powi(5)).min(MOST_EFFICIENT);
    let watts = share * 0.5 * thrust * speed;
    let peak = STROUHAL * speed / diameter;
    // Un trou minuscule siffle surtout en ultrasons : seul le bas du bruit s'entend.
    let highest = f64::from(HIGHEST) / 2.0;
    let lost = 20.0 * (peak / highest).max(1.0).log10();
    let level = 10.0 * (watts / 1e-12).log10() - 11.0 - lost;
    (level.is_finite() && peak.is_finite())
        .then_some((peak.clamp(40.0, highest) as f32, level as f32))
}

/// Boucle de souffle dont le sommet est à `hz`.
#[must_use]
pub fn hiss(hz: f32, level: f32, seed: u32) -> Rendered {
    let partials = HAYSTACK
        .iter()
        .map(|(ratio, share)| (hz * ratio, *share))
        .filter(|(hz, _)| *hz < HIGHEST)
        .map(|(hz, pressure)| Partial {
            hz,
            // Bande large : une bosse, pas une note.
            decay: 2.0 * hz,
            pressure,
        })
        .collect();
    Scrape::of(partials, level, seed).render()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faster_is_louder_and_smaller_is_higher() {
        // Poussée = débit × vitesse ; à diamètre et densité égaux, le bruit suit U⁸.
        let jet = |speed: f64, d: f64| {
            let flow = 1.2 * speed * std::f64::consts::FRAC_PI_4 * d * d;
            jet_noise(flow, flow * speed, d).unwrap()
        };
        let (slow, fast) = (jet(100.0, 0.05), jet(200.0, 0.05));
        assert!((fast.1 - slow.1 - 24.1).abs() < 0.1, "{slow:?} {fast:?}");
        assert!((fast.0 / slow.0 - 2.0).abs() < 0.01);
        assert!(jet(200.0, 0.01).0 > 4.0 * fast.0);
        // L'air d'une porte ouverte ne s'entend pas.
        assert!(jet(1.0, 1.0).1 < 0.0);
        assert_eq!(jet_noise(0.0, 0.0, 0.1), None);
    }

    #[test]
    fn the_loop_is_a_steady_breath() {
        let sound = hiss(4000.0, 90.0, 3);
        let half = sound.samples.len() / 2;
        let power = |s: &[f32]| s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32;
        let (a, b) = (power(&sound.samples[..half]), power(&sound.samples[half..]));
        assert!((a / b - 1.0).abs() < 0.2, "{a} {b}");
    }
}
