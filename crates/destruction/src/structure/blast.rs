//! Souffle d'une explosion sur un bâtiment.
//!
//! La surpression et la durée viennent de celui qui simule l'explosion. Ici, elles deviennent
//! un effort sur chaque élément porteur : une charge plus brève que l'oscillation propre de
//! l'élément pousse moins qu'une charge posée, une charge longue pousse deux fois plus
//! (oscillateur à un degré de liberté, Biggs, 1964).

use std::f64::consts::PI;

use super::shape::Part;

/// Onde de choc en un point.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Wave {
    /// Surpression incidente (Pa).
    pub peak: f64,
    /// Impulsion de la phase positive (Pa·s).
    pub impulse: f64,
}

impl Wave {
    /// Explosion de `tnt` kg de TNT à `distance` m, au ras du sol (Kinney et Graham, 1985).
    #[must_use]
    pub fn of_tnt(tnt: f64, distance: f64) -> Self {
        const ATMOSPHERE: f64 = 101_325.0;
        if tnt <= 0.0 {
            return Self::default();
        }
        // Le sol renvoie la moitié de l'énergie vers le haut : 1,8 fois la charge.
        let root = (1.8 * tnt).cbrt();
        let z = (distance / root).max(0.1);
        let sq = |x: f64| 1.0 + x * x;
        let peak = ATMOSPHERE * 808.0 * sq(z / 4.5)
            / (sq(z / 0.048).sqrt() * sq(z / 0.32).sqrt() * sq(z / 1.35).sqrt());
        let time = 0.98 * (1.0 + (z / 0.54).powi(10))
            / ((1.0 + (z / 0.02).powi(3)) * (1.0 + (z / 0.74).powi(6)) * sq(z / 6.9).sqrt())
            * root
            * 1e-3;
        Self {
            peak,
            impulse: 0.5 * peak * time,
        }
    }

    /// Surpression une fois réfléchie par une paroi de face (Rankine et Hugoniot, air).
    #[must_use]
    pub fn reflected(&self) -> f64 {
        const ATMOSPHERE: f64 = 101_325.0;
        2.0 * self.peak * (7.0 * ATMOSPHERE + 4.0 * self.peak) / (7.0 * ATMOSPHERE + self.peak)
    }
}

/// Force statique (N) qui a le même effet que `wave` sur `part`, prise de face sur `area` m².
#[must_use]
pub fn equivalent_force(part: &Part, wave: &Wave, area: f64) -> f64 {
    if wave.peak <= 0.0 {
        return 0.0;
    }
    let force = wave.reflected() * area;
    let time = 2.0 * wave.impulse / wave.peak;
    let half = part.block.half;
    let long = 2.0 * half.max_element();
    let thin = 2.0 * half.min_element();
    // Première période d'une poutre appuyée : T = 2·L²/π · √(ρ·A / (E·I)).
    let period = 2.0 * long * long / PI * (12.0 * part.law.density / part.law.young).sqrt() / thin;
    // Triangle bref : π·td/T ; long : 2.
    let gain = PI * time / period.max(1e-6);
    force * 2.0 * gain / (gain * gain + 4.0).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_blast_follows_the_published_curves() {
        // 1 kg de TNT au sol, à 1,22 m/kg^⅓ d'une charge de 1,8 kg.
        let near = Wave::of_tnt(100.0, 10.0);
        let far = Wave::of_tnt(100.0, 40.0);
        // Swisdak (1994), explosion au sol, Z = 2,15 m/kg^⅓ : environ 180 kPa ; Z = 8,6 : 17 kPa.
        assert!((130e3..260e3).contains(&near.peak), "{near:?}");
        assert!((11e3..24e3).contains(&far.peak), "{far:?}");
        assert!(near.reflected() > 2.0 * near.peak);
        assert!((far.reflected() / far.peak - 2.0).abs() < 0.3);
    }
}
