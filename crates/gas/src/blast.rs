//! Onde de choc d'une explosion.
//!
//! La pression et la durée en un point suivent les lois de Kinney et Graham (1985), mesurées
//! sur de vraies explosions et ramenées à la masse de TNT de même énergie.

use crate::outside::SEA_LEVEL;

/// Énergie d'un kilogramme de TNT (J).
pub const TNT: f64 = 4.6e6;
/// Vitesse de l'onde une fois loin (m/s).
pub(crate) const FRONT_SPEED: f64 = 343.0;

/// Onde de choc en un point.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize)]
pub struct Shock {
    /// Surpression (Pa) à l'arrivée de l'onde.
    pub pressure: f64,
    /// Durée de la poussée (s).
    pub duration: f64,
    /// Surpression cumulée (Pa.s).
    pub impulse: f64,
}

/// Onde de choc à `distance` m d'une explosion de `energy` J, en champ libre.
#[must_use]
pub fn shock(energy: f64, distance: f64) -> Shock {
    let scale = (energy / TNT).max(0.0).cbrt();
    if scale <= 0.0 {
        return Shock::default();
    }
    let z = (distance / scale).max(0.05);
    let bump = |at: f64, power: i32| 1.0 + (z / at).powi(power);
    let pressure =
        SEA_LEVEL * 808.0 * bump(4.5, 2) / (bump(0.048, 2) * bump(0.32, 2) * bump(1.35, 2)).sqrt();
    let duration =
        scale * 0.980 * bump(0.54, 10) / (bump(0.02, 3) * bump(0.74, 6) * bump(6.9, 2).sqrt());
    Shock {
        pressure,
        duration,
        // Décroissance exponentielle de Friedlander.
        impulse: pressure * duration * (-1.0_f64).exp(),
    }
}

impl Shock {
    /// Surpression (Pa) sur une surface qui fait face à l'onde.
    #[must_use]
    pub fn reflected(&self) -> f64 {
        let (p, p0) = (self.pressure, SEA_LEVEL);
        2.0 * p * (7.0 * p0 + 4.0 * p) / (7.0 * p0 + p)
    }

    /// Impulsion (N.s) donnée à un objet : l'onde se réfléchit sur lui le temps d'en faire le
    /// tour, puis l'air en mouvement le pousse. `drag_area` : surface de traînée (m²), `size` :
    /// demi-taille (m).
    #[must_use]
    pub fn push(&self, drag_area: f64, size: f64) -> f64 {
        let (p, p0) = (self.pressure, SEA_LEVEL);
        let reflected = self.reflected();
        let wind = 2.5 * p * p / (7.0 * p0 + p);
        let speed = FRONT_SPEED * (1.0 + 6.0 * p / (7.0 * p0)).sqrt();
        let around = (3.0 * size / speed).min(self.duration);
        let share = self.impulse / p.max(1e-9);
        drag_area * (reflected * around / 2.0 + wind * share).min(reflected * share)
    }

    /// Même onde, derrière un mur : elle le contourne très affaiblie.
    #[must_use]
    pub fn sheltered(self) -> Self {
        const LEFT: f64 = 0.3;
        Self {
            pressure: self.pressure * LEFT,
            impulse: self.impulse * LEFT,
            ..self
        }
    }
}
