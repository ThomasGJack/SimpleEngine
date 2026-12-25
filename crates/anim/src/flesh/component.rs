//! Composant `Flesh` : corpulence et fermeté d'un personnage.

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

use super::Build;

/// Chair d'un personnage. Facultatif : sans lui, un corps humain a une chair moyenne.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Flesh {
    /// Corpulence : épaisseur de la chair, 1 = moyenne (0,3 à 2,5).
    pub fat: f32,
    /// Fermeté, 1 = moyenne : plus haut, la chair s'écrase et ballotte moins (0,3 à 4).
    pub firm: f32,
    /// `false` : la peau suit les os sans se déformer. Les chocs restent amortis.
    pub shown: bool,
}

impl Default for Flesh {
    fn default() -> Self {
        Self {
            fat: 1.0,
            firm: 1.0,
            shown: true,
        }
    }
}

impl Flesh {
    /// Réglages gardés dans leurs bornes.
    #[must_use]
    pub fn build(&self) -> Build {
        let within = |v: f32, low, high| if v.is_finite() { v.clamp(low, high) } else { 1.0 };
        Build {
            fat: within(self.fat, 0.3, 2.5),
            firm: within(self.firm, 0.3, 4.0),
        }
    }
}
