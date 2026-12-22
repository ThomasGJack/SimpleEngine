//! Souffle d'une explosion sur un bâtiment.
//!
//! La surpression et la durée viennent de celui qui simule l'explosion. Ici, elles deviennent
//! un effort sur chaque élément porteur : une charge plus brève que l'oscillation propre de
//! l'élément pousse moins qu'une charge posée, une charge longue pousse deux fois plus
//! (oscillateur à un degré de liberté, Biggs, 1964).

use std::f64::consts::PI;

use glam::DVec3;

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
        let time = 980.0 * (1.0 + (z / 0.54).powi(10))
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

/// Force statique (N) qui a le même effet que `wave` sur `part`, prise de face sur `area` m²,
/// dans le sens `way` (monde), à travers son axe `axis`.
#[must_use]
pub fn equivalent_force(part: &Part, wave: &Wave, area: f64, (axis, way): (usize, DVec3)) -> f64 {
    if wave.peak <= 0.0 {
        return 0.0;
    }
    // Un souffle bref fissure une paroi sans la renverser : il lui faut de quoi soulever son
    // centre jusqu'au point de bascule (Housner, 1963).
    let depth = 2.0 * part.block.half[axis];
    let tall = 2.0 * part.block.half.max_element();
    // Une dalle soulevée de moins que sa demi-épaisseur retombe sur ses appuis.
    let rise = if way.y > 0.7 * way.length() {
        0.5 * depth
    } else {
        0.5 * (tall.hypot(depth) - tall)
    };
    let speed = wave.impulse * wave.reflected() / wave.peak / (part.law.density * depth);
    if 0.5 * speed * speed < 9.81 * rise {
        return 0.0;
    }
    let force = wave.reflected() * area;
    let time = 2.0 * wave.impulse / wave.peak;
    let period = period(part);
    // Triangle bref : π·td/T ; long : 2.
    let gain = PI * time / period.max(1e-6);
    force * 2.0 * gain / (gain * gain + 4.0).sqrt() * (1.0 + 1.0 / (PATIENCE * PATIENCE))
}

/// Un élément réagit au souffle en quelques-unes de ses périodes ; plus longtemps, l'onde est
/// passée. L'inertie du bâtiment compte pendant ce temps-là.
const PATIENCE: f64 = 3.0;

/// Première période (s) d'une poutre appuyée : T = 2·L²/π · √(ρ·A / (E·I)).
fn period(part: &Part) -> f64 {
    let long = 2.0 * part.block.half.max_element();
    let thin = 2.0 * part.block.half.min_element();
    2.0 * long * long / PI * (12.0 * part.law.density / part.law.young).sqrt() / thin
}

/// Raideur (N/m) qui oppose au souffle l'inertie de `mass` kg de `part` : m·(2π / 3T)². Seule,
/// elle retirerait un dixième à la réponse de l'élément, déjà rendu par [`equivalent_force`].
#[must_use]
pub fn inertia(part: &Part, mass: f64) -> f64 {
    mass * (2.0 * PI / (PATIENCE * period(part).max(1e-4))).powi(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_blast_agrees_with_an_independent_law() {
        // Brode (1959), en bars, de 0,1 à 10 bars : autre ajustement, écart connu de 35 %.
        for (tnt, distance) in [(100.0, 10.0), (100.0, 20.0), (100.0, 40.0), (5.0, 5.0)] {
            let z = distance / f64::cbrt(1.8 * tnt);
            let brode = (0.975 / z + 1.455 / z.powi(2) + 5.85 / z.powi(3) - 0.019) * 1e5;
            let wave = Wave::of_tnt(tnt, distance);
            assert!((wave.peak / brode - 1.0).abs() < 0.4, "{wave:?} / {brode}");
            assert!(wave.reflected() > 2.0 * wave.peak);
            // De 1 à 50 ms de surpression pour ces charges.
            let time = 2.0 * wave.impulse / wave.peak;
            assert!((1e-3..50e-3).contains(&time), "{time}");
        }
    }
}
