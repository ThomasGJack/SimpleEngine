//! Écrasement de la tôle : la loi des essais de choc.
//!
//! La force qui écrase un mètre de carrosserie croît avec l'enfoncement (Campbell 1974, puis
//! CRASH3 de la NHTSA) : `F = A + B·C`. Un choc d'énergie `E` enfonce donc la tôle jusqu'à ce
//! que `∫(A + B·C)` l'ait absorbée. Une berline de 1 500 kg contre un mur à 56 km/h perd ainsi
//! environ 60 cm.

/// Raideur d'une face : force par mètre de large au premier pli (N/m) et sa croissance (N/m²).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stiffness {
    /// `A` : force au premier pli.
    pub start: f32,
    /// `B` : force gagnée par mètre d'enfoncement.
    pub growth: f32,
}

impl Stiffness {
    /// Face avant d'une voiture de taille moyenne.
    pub const FRONT: Self = Self {
        start: 50_000.0,
        growth: 500_000.0,
    };
    /// Face arrière.
    pub const REAR: Self = Self {
        start: 45_000.0,
        growth: 380_000.0,
    };
    /// Flanc : une portière cède plus vite.
    pub const SIDE: Self = Self {
        start: 25_000.0,
        growth: 420_000.0,
    };
    /// Toit.
    pub const ROOF: Self = Self {
        start: 40_000.0,
        growth: 600_000.0,
    };

    /// Raideur multipliée par `k`.
    #[must_use]
    pub fn times(self, k: f32) -> Self {
        Self {
            start: self.start * k,
            growth: self.growth * k,
        }
    }

    /// Énergie (J par mètre de large) qui enfonce la tôle de `depth` mètres.
    #[must_use]
    pub fn energy(self, depth: f32) -> f32 {
        let c = depth.max(0.0);
        self.start * c + 0.5 * self.growth * c * c
    }

    /// Enfoncement (m) où l'énergie est absorbée par des bandes de largeur `width`, chacune
    /// touchée après `gaps[i]` mètres (un mur de biais prend d'abord un coin).
    #[must_use]
    pub fn depth(self, energy: f32, width: f32, gaps: &[f32], most: f32) -> f32 {
        let spent = |c: f32| gaps.iter().map(|g| self.energy(c - g) * width).sum::<f32>();
        if gaps.is_empty() || energy <= 0.0 {
            return 0.0;
        }
        let (mut low, mut high) = (0.0f32, most);
        if spent(most) <= energy {
            return most;
        }
        // 20 moitiés : moins d'un centième de millimètre.
        for _ in 0..20 {
            let middle = 0.5 * (low + high);
            if spent(middle) < energy {
                low = middle;
            } else {
                high = middle;
            }
        }
        0.5 * (low + high)
    }
}

/// Énergie (J) que la tôle garde quand deux corps se rapprochent à `closing` m/s, `ease` étant
/// leur facilité à bouger au point de contact (1/kg).
#[must_use]
pub fn absorbed(closing: f32, ease: f32) -> f32 {
    let e = crate::impact::restitution(closing);
    0.5 * closing * closing / ease.max(1e-9) * (1.0 - e * e)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall(mass: f32, kmh: f32, width: f32) -> f32 {
        let gaps = vec![0.0; 10];
        let energy = absorbed(kmh / 3.6, 1.0 / mass);
        Stiffness::FRONT.depth(energy, width / 10.0, &gaps, 3.0)
    }

    /// Essais NHTSA et Euro NCAP : 0,5 à 0,7 m à 56 km/h contre un mur plein ; un choc de
    /// parking ne laisse presque rien.
    #[test]
    fn crush_matches_crash_tests() {
        let full = wall(1500.0, 56.0, 1.75);
        assert!((0.5..0.7).contains(&full), "{full}");
        assert!(wall(1500.0, 5.0, 1.75) < 0.03);
        // Choc décalé (40 % de la largeur, 64 km/h) : bien plus profond.
        let offset = wall(1500.0, 64.0, 0.7);
        assert!((0.95..1.35).contains(&offset), "{offset}");
        // Au-delà du premier pli, l'enfoncement croît comme la vitesse.
        let ratio = (wall(1500.0, 100.0, 1.75) + 0.1) / (wall(1500.0, 50.0, 1.75) + 0.1);
        assert!((ratio - 2.0).abs() < 0.12, "{ratio}");
    }

    #[test]
    fn a_slanted_wall_bites_the_corner_first() {
        let slant: Vec<f32> = (0..10).map(|i| i as f32 * 0.08).collect();
        let energy = 60_000.0;
        let deep = Stiffness::FRONT.depth(energy, 0.175, &slant, 3.0);
        let flat = Stiffness::FRONT.depth(energy, 0.175, &[0.0; 10], 3.0);
        assert!(deep > flat * 1.3, "{deep} {flat}");
        let spent: f32 = slant
            .iter()
            .map(|g| Stiffness::FRONT.energy(deep - g) * 0.175)
            .sum();
        assert!((spent / energy - 1.0).abs() < 1e-3);
    }
}
