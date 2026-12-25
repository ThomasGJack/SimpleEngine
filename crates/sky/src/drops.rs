//! Gouttes de pluie (phase 194) : combien il y en a, de quelle taille, et à quelle vitesse elles
//! tombent.
//!
//! Répartition de Marshall et Palmer (1948) : `8 000 e^(−ΛD)` gouttes par mètre cube et par
//! millimètre de diamètre, avec `Λ = 4,1 R^−0,21` pour `R` mm/h. Vitesse de chute mesurée par Gunn
//! et Kinzer (1949), par la formule d'Atlas, Srivastava et Sekhon (1973).

/// Gouttes par mètre cube et par millimètre à diamètre nul.
const N0: f32 = 8000.0;
/// Plus grosse goutte (mm) : au-delà, elle se brise en tombant.
const BIGGEST: f32 = 6.0;

/// Pluie d'une intensité donnée.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DropField {
    /// Décroissance du nombre de gouttes avec leur taille (1/mm).
    pub slope: f32,
}

impl DropField {
    /// Gouttes d'une pluie de `rate` mm/h.
    #[must_use]
    pub fn new(rate: f32) -> Self {
        Self {
            slope: 4.1 * rate.max(1e-3).powf(-0.21),
        }
    }

    /// Gouttes par mètre cube d'un diamètre compris entre `from` et `to` (mm).
    #[must_use]
    pub fn count(&self, from: f32, to: f32) -> f32 {
        let tail = |d: f32| (-self.slope * d.clamp(0.0, BIGGEST)).exp();
        N0 / self.slope * (tail(from) - tail(to)).max(0.0)
    }

    /// Diamètre (mm) d'une goutte tirée au sort parmi celles de plus de `least` mm ; `chance`
    /// de 0 à 1. C'est la formule du shader `rain.wgsl`.
    #[must_use]
    pub fn draw(&self, least: f32, chance: f32) -> f32 {
        let least = least.min(BIGGEST);
        let last = 1.0 - (-self.slope * (BIGGEST - least)).exp();
        least - (1.0 - chance.clamp(0.0, 1.0) * last).ln() / self.slope
    }

    /// Plus petite goutte (mm) à dessiner pour ne pas dépasser `budget` gouttes par mètre cube.
    #[must_use]
    pub fn least_for(&self, budget: f32) -> f32 {
        ((N0 / self.slope / budget.max(1e-6)).ln() / self.slope).clamp(0.0, BIGGEST)
    }
}

/// Vitesse de chute (m/s) d'une goutte de `diameter` mm dans l'air calme, au niveau de la mer.
#[must_use]
pub fn fall_speed(diameter: f32) -> f32 {
    let d = diameter.clamp(0.0, BIGGEST);
    // Sous un demi-millimètre, la formule d'Atlas passe sous zéro : la vitesse y suit la taille.
    (9.65 - 10.3 * (-0.6 * d).exp()).max(4.0 * d.min(0.5))
}

/// Diamètre moyen en volume (mm) des gouttes d'une pluie de `rate` mm/h.
#[must_use]
pub fn mean_diameter(rate: f32) -> f32 {
    3.67 / DropField::new(rate).slope
}

/// Eau (mm/h) que portent les gouttes d'une pluie : leur volume par leur vitesse. Retrouve à peu
/// près l'intensité de départ, ce que Marshall et Palmer avaient vérifié.
#[must_use]
pub fn rate_of(field: DropField) -> f32 {
    const STEP: f32 = 0.05;
    (0..(BIGGEST / STEP) as usize)
        .map(|i| {
            let d = (i as f32 + 0.5) * STEP;
            let count = field.count(d - 0.5 * STEP, d + 0.5 * STEP);
            // mm³ par m² et par seconde, puis mm par heure.
            count * std::f32::consts::PI / 6.0 * d.powi(3) * fall_speed(d) * 3600.0 * 1e-6
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gunn et Kinzer (1949) : diamètre (mm) et vitesse (m/s).
    const MEASURED: [(f32, f32); 13] = [
        (0.5, 2.06),
        (0.8, 3.27),
        (1.0, 4.03),
        (1.2, 4.64),
        (1.6, 5.65),
        (1.8, 6.09),
        (2.0, 6.49),
        (2.6, 7.57),
        (3.0, 8.06),
        (3.6, 8.60),
        (4.0, 8.83),
        (5.0, 9.09),
        (5.8, 9.17),
    ];

    #[test]
    fn drops_fall_as_measured() {
        for (d, speed) in MEASURED {
            let v = fall_speed(d);
            assert!(
                (v / speed - 1.0).abs() < 0.05,
                "{d} mm : {v} contre {speed}"
            );
        }
        assert_eq!(fall_speed(0.0), 0.0);
        assert!(fall_speed(0.2) < fall_speed(0.4));
    }

    #[test]
    fn drawn_drops_follow_marshall_and_palmer() {
        for rate in [1.0, 10.0, 50.0] {
            let field = DropField::new(rate);
            let least = field.least_for(100.0);
            let total = field.count(least, BIGGEST);
            let n = 200_000;
            let mut bins = [0u32; 12];
            for i in 0..n {
                let d = field.draw(least, (i as f32 + 0.5) / n as f32);
                bins[(d * 2.0) as usize % 12] += 1;
            }
            for (i, drawn) in bins.iter().enumerate() {
                let (a, b) = (i as f32 * 0.5, (i + 1) as f32 * 0.5);
                let expected = field.count(a.max(least), b.max(least)) / total;
                let got = *drawn as f32 / n as f32;
                assert!((got - expected).abs() < 0.005, "{a} mm : {got} {expected}");
            }
            let back = rate_of(field);
            assert!(
                (0.7..1.4).contains(&(back / rate)),
                "{back} pour {rate} mm/h"
            );
        }
    }
}
