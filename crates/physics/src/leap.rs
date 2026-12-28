//! Saut d'un corps (phase 202) : les jambes poussent, le corps part, la pesanteur fait le reste.
//!
//! Chez des sauteurs mesurés (Thomas, Jones et Dos'Santos, 2022), la force moyenne au sol est de
//! 20,5 N/kg pendant 0,249 s pour un bond de 36 cm : `v = (F/m − g) t = 2,66 m/s` et
//! `h = v² / 2g = 36 cm`. La poussée se fait sur [`PUSH`] mètres ; avec une charge, la même force
//! lève plus de masse et le bond est plus court.

/// Course du bassin (m) pendant la poussée des jambes.
pub const PUSH: f32 = 0.33;

/// Élan d'un saut.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Leap {
    /// Vitesse au départ du sol (m/s).
    pub speed: f32,
    /// Durée de la poussée (s).
    pub seconds: f32,
    /// Force moyenne des jambes sur le sol (N).
    pub force: f32,
}

impl Leap {
    /// Saut d'un corps de `mass` kg qui, sans charge, monte de `height` mètres, quand il porte
    /// `load` kg.
    #[must_use]
    pub fn new(height: f32, mass: f32, load: f32, gravity: f32) -> Self {
        let mass = mass.max(1.0);
        let all = mass + load.max(0.0);
        // Travail des jambes : F d = m g d + m v² / 2.
        let force = mass * gravity * (1.0 + height.max(0.0) / PUSH);
        let speed = if load > 0.0 {
            (2.0 * PUSH * (force / all - gravity)).max(0.0).sqrt()
        } else {
            (2.0 * gravity * height.max(0.0)).sqrt()
        };
        Self {
            speed,
            seconds: if speed > 0.0 { 2.0 * PUSH / speed } else { 0.0 },
            force,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_measured_jump_is_found_again() {
        let leap = Leap::new(0.36, 77.0, 0.0, 9.81);
        assert!((leap.speed - 2.66).abs() < 0.01, "{leap:?}");
        assert!((leap.seconds - 0.249).abs() < 0.005, "{leap:?}");
        assert!((leap.force / 77.0 - 20.48).abs() < 0.1, "{leap:?}");
        let loaded = Leap::new(0.36, 77.0, 20.0, 9.81);
        let height = loaded.speed.powi(2) / (2.0 * 9.81);
        assert!((0.15..0.30).contains(&height), "{height}");
        assert_eq!(Leap::new(0.36, 77.0, 200.0, 9.81).speed, 0.0);
    }
}
