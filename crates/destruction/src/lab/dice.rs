//! Comment un verre se morcelle : l'énergie gardée par la trempe paye les fissures.
//!
//! Loi mesurée par Pourmoghaddam et Schneider (2018), reprise par Nielsen et al.,
//! « The in-plane expansion of fractured thermally pre-stressed glass panes » (2021),
//! équations 2 et 3 : `U = (1 − ν)·σ²/(5E)`, puis `log U = 0,643·log λ + 5,30` (λ en morceaux
//! par mm²), et une pente de 0,381 pour les gros morceaux.

/// Verre dont on compte les morceaux dans la norme : un carré de 50 mm.
pub const COUNTING_SQUARE: f64 = 0.05;

/// Énergie (J/m³) gardée par une trempe dont la surface est comprimée de `surface` (Pa).
#[must_use]
pub fn stored(surface: f64, young: f64, poisson: f64) -> f64 {
    (1.0 - poisson) * surface * surface / (5.0 * young)
}

/// Morceaux par mètre carré d'un verre trempé brisé.
#[must_use]
pub fn density(surface: f64, young: f64, poisson: f64) -> f64 {
    let energy = stored(surface, young, poisson).max(1.0).log10();
    let fine = (energy - 5.30) / 0.643;
    let coarse = (energy - 4.78) / 0.381;
    // Les deux droites se croisent vers 0,01 morceau par mm².
    1e6 * 10.0_f64.powf(if fine > -2.0 { fine } else { coarse.min(-2.0) })
}

/// Morceaux dans le carré de comptage de l'EN 12150.
#[must_use]
pub fn counted(surface: f64, young: f64, poisson: f64) -> f64 {
    density(surface, young, poisson) * COUNTING_SQUARE * COUNTING_SQUARE
}

/// Morceaux exigés par l'EN 12150-1 pour une épaisseur (m).
#[must_use]
pub fn required(thick: f64) -> u32 {
    if thick < 0.0035 {
        15
    } else if thick < 0.0135 {
        40
    } else {
        30
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tempered_glass_breaks_as_finely_as_measured() {
        let count = |mpa: f64| counted(mpa * 1e6, 70e9, 0.23);
        // Régression de Mognato et al. (2011), 4 à 10 mm : n = 4,5·σ − 357.
        assert!((count(100.0) / 93.0 - 1.0).abs() < 0.2, "{}", count(100.0));
        // La norme demande 40 morceaux ; les usines l'atteignent entre 80 et 90 MPa.
        assert!(count(90.0) >= 40.0 && count(70.0) < 40.0);
        // Un verre à peine trempé casse en grands morceaux.
        assert!(count(40.0) < 12.0);
        for pair in [30.0, 45.0, 60.0, 75.0, 90.0, 120.0].windows(2) {
            assert!(count(pair[0]) < count(pair[1]));
        }
    }
}
