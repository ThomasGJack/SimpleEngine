//! Paramètres physiques du tissu (valeurs par défaut = `config.yaml` de NeDO, unités SI).

use glam::Vec3;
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

/// Air qui souffle sur le tissu (repère de la simulation).
///
/// Chaque facette est une plaque mince inclinée : force normale `½ ρ C A |v| vₙ`
/// (Hoerner, 1965 : proportionnelle au sinus de l'incidence, `C` = 1,2 de face) et
/// frottement le long du tissu, `v` étant la vitesse de l'air par rapport au tissu. Un tissu
/// parallèle au vent serait stable avec ces seules forces : le battement vient du sillage, que
/// la simulation ne calcule pas. Il est approché par une onde de travers qui descend le vent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClothAir {
    /// Vitesse de l'air (m/s).
    pub wind: Vec3,
    /// Longueur d'onde du battement (m), environ la longueur libre du tissu ; 0 : aucun.
    pub flutter: f32,
    /// Temps (s), pour la phase du battement.
    pub time: f64,
    /// Coefficient de frottement le long du tissu, ses deux faces comprises : 0,05 pour une
    /// étoffe, 0,4 pour des cheveux que l'air traverse.
    pub friction: f32,
}

impl Default for ClothAir {
    fn default() -> Self {
        Self {
            wind: Vec3::ZERO,
            flutter: 0.0,
            time: 0.0,
            friction: 0.05,
        }
    }
}

impl ClothAir {
    /// Masse volumique de l'air à 20 °C (kg/m³).
    const DENSITY: f32 = 1.204_58;
    /// Plaque de face au vent.
    const NORMAL: f32 = 1.2;
    /// Vitesse de travers du sillage, en part du vent.
    const SWAY: f32 = 0.15;
    /// Vitesse à laquelle les tourbillons descendent le vent, en part du vent.
    const CONVECTION: f32 = 0.6;

    /// Vent et `½ ρ C` ; travers et phase (rad) ; nombre d'onde le long du vent (rad/m) et
    /// `½ ρ C` du frottement.
    pub(crate) fn uniforms(&self) -> [[f32; 4]; 3] {
        let half = 0.5 * Self::DENSITY;
        let speed = self.wind.length();
        let (mut across, mut phase, mut wave) = (Vec3::ZERO, 0.0, Vec3::ZERO);
        if self.flutter > 0.0 && speed > 1e-3 {
            let along = self.wind / speed;
            let turn = std::f64::consts::TAU / f64::from(self.flutter);
            across = along.cross(Vec3::Y).normalize_or_zero() * (Self::SWAY * speed);
            phase = (turn * f64::from(Self::CONVECTION * speed) * self.time)
                .rem_euclid(std::f64::consts::TAU) as f32;
            wave = along * turn as f32;
        }
        [
            self.wind.extend(half * Self::NORMAL).to_array(),
            across.extend(phase).to_array(),
            wave.extend(half * self.friction).to_array(),
        ]
    }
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
    /// Déplacement maximal (m) d'un sommet par itération du solveur classique : une facette
    /// écrasée donne une énergie sans borne.
    pub const CLASSIC_REACH: f64 = 0.0085;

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
