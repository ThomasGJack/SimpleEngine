//! Paramètres physiques du tissu (valeurs par défaut = `config.yaml` de NeDO, unités SI).

use serde::{Deserialize, Serialize};

/// Solveur utilisé à chaque itération.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SolverKind {
    /// Optimiseur appris NeDO si des poids `.senedo` sont chargés, sinon classique.
    #[default]
    Auto,
    /// Optimiseur appris NeDO (exige des poids).
    Nedo,
    /// Descente de gradient préconditionnée (Jacobi), sans réseau : le repli.
    Classique,
}

/// Paramètres d'une simulation de tissu.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClothParams {
    /// Masse surfacique (kg/m²).
    pub density: f32,
    /// Module de cisaillement de l'étirement (N/m, épaisseur incluse).
    pub tri_ke: f32,
    /// Module de surface (N/m).
    pub tri_ka: f32,
    /// Raideur de flexion (0,5 × edge_ke × longueur × angle²).
    pub edge_ke: f32,
    /// Gravité (m/s², vers −Y).
    pub gravity: f32,
    /// Pas de temps d'un sous-pas (s). NeDO est entraîné à 1/300 s.
    pub dt: f32,
    /// Itérations du solveur par sous-pas.
    pub iterations: u32,
    /// Rayon de contact avec le corps (m), en plus du rayon des capsules.
    pub contact_radius: f32,
    /// Raideur du contact avec le corps.
    pub contact_stiffness: f32,
    /// Pas relatif du solveur classique (0 à 1).
    pub classic_step: f32,
    /// Solveur.
    pub solver: SolverKind,
}

impl Default for ClothParams {
    fn default() -> Self {
        Self {
            density: 0.2,
            tri_ke: 10.0,
            tri_ka: 20.0,
            edge_ke: 1e-3,
            gravity: 9.81,
            dt: 1.0 / 300.0,
            iterations: 5,
            contact_radius: 0.004,
            contact_stiffness: 1000.0,
            classic_step: 0.6,
            solver: SolverKind::Auto,
        }
    }
}

impl ClothParams {
    /// (bulk, slope) de l'énergie d'étirement, comme `_stretching_coefficients` de NeDO :
    /// prolongement C¹ sous det = 1e-20.
    #[must_use]
    pub fn stretching_coefficients(&self) -> (f64, f64) {
        let mu = f64::from(self.tri_ke);
        let bulk = f64::from(self.tri_ka) + mu;
        let slope = (bulk * (1e-10 - 1.0) - mu) / 2e-10;
        (bulk, slope)
    }

    /// Plafond du log du pas appris (rayon de déplacement d'une itération : 0,5 × 0,85 ×
    /// 0,02 m, valeur de NeDO avec « Divide and Truncate »).
    #[must_use]
    pub fn max_log_scale() -> f32 {
        (0.5_f32 * 0.85 * 0.02).ln()
    }
}
