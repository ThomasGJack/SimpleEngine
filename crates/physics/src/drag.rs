//! Traînée imposée : un objet dont on connaît le coefficient de traînée mesuré.
//!
//! Sans ce composant, le moteur calcule la traînée d'après la forme et la vitesse
//! (`se_wind`, `se_liquid`). C'est ce qu'il faut dans un jeu ; un essai de référence, lui,
//! impose ses propres coefficients.
//!
//! Une scène sans `Environment` n'a pas d'air ; un seul objet qui porte ce composant y met un air
//! calme, pour tous les objets.

use se_ecs::bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// Coefficient de traînée fixe d'un objet, dans l'air comme dans l'eau.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ImposedDrag {
    /// Coefficient de traînée, rapporté à la surface vue de face (sphère lisse : 0,47 ;
    /// plaque : 1,2). 0 : ni l'air ni l'eau ne freinent l'objet.
    pub coefficient: f32,
    /// Masse volumique de l'air autour de lui (kg/m³) ; celle du moteur si absente.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub air_density: Option<f32>,
    /// Frein des vagues qu'il fait en flottant (N·s/m) ; calculé d'après sa taille si absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wave_damping: Option<f32>,
}

impl Default for ImposedDrag {
    fn default() -> Self {
        Self::new(0.47)
    }
}

impl ImposedDrag {
    /// Coefficient fixe, dans l'air du moteur.
    #[must_use]
    pub fn new(coefficient: f32) -> Self {
        Self {
            coefficient,
            air_density: None,
            wave_damping: None,
        }
    }

    /// Valeurs utilisables : ni négatives, ni infinies.
    #[must_use]
    pub fn checked(self) -> Self {
        let sane = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        Self {
            coefficient: sane(self.coefficient),
            air_density: self.air_density.map(sane),
            wave_damping: self.wave_damping.map(sane),
        }
    }
}
