//! Éclat des astres et lumière qu'ils apportent.

use crate::Planet;
use crate::bodies::{AU, Ephemeris};
use glam::DVec3;

/// Éclairement (lux) d'un astre de magnitude 0, hors de l'atmosphère.
pub const MAG_ZERO_LUX: f64 = 2.54e-6;

/// Éclairement (lux) d'un astre de cette magnitude, hors de l'atmosphère.
#[must_use]
pub fn lux_of_magnitude(magnitude: f64) -> f64 {
    MAG_ZERO_LUX * 10f64.powf(-0.4 * magnitude)
}

/// Éclairement (lux) de la lune face à elle, hors de l'atmosphère, selon l'angle de phase
/// (degrés, 0 : pleine) et sa distance (km). Loi de Krisciunas et Schaefer (1991).
#[must_use]
pub fn moonlight(phase_angle: f64, distance: f64) -> f64 {
    let a = phase_angle.abs();
    let magnitude = -12.73 + 0.026 * a + 4e-9 * a.powi(4);
    lux_of_magnitude(magnitude) * (384_400.0 / distance.max(1.0)).powi(2)
}

/// Magnitude d'une planète vue de la Terre (formules de G. Müller, reprises par J. Meeus).
#[must_use]
pub fn planet_magnitude(sky: &Ephemeris, planet: Planet) -> f64 {
    let k = planet as usize;
    let (seen, lit) = (sky.planets[k], sky.planets_from_sun[k]);
    let i = seen.angle_between(lit).to_degrees();
    let far = 5.0 * (seen.length() / AU * lit.length() / AU).log10();
    far + match planet {
        Planet::Mercury => -0.42 + (0.038 + (-0.000_273 + 0.000_002 * i) * i) * i,
        Planet::Venus => -4.40 + (0.000_9 + (0.000_239 - 0.000_000_65 * i) * i) * i,
        Planet::Mars => -1.52 + 0.016 * i,
        Planet::Jupiter => -9.40 + 0.005 * i,
        Planet::Saturn => {
            // Anneaux : d'autant plus brillants qu'ils sont vus de haut.
            let (ra, dec) = (40.589_f64.to_radians(), 83.537_f64.to_radians());
            let pole = DVec3::new(dec.cos() * ra.cos(), dec.cos() * ra.sin(), dec.sin());
            let open = (sky.from_j2000 * pole).dot(seen.normalize()).abs();
            -8.88 + 0.044 * i.min(6.5) - 2.60 * open + 1.25 * open * open
        }
    }
}
