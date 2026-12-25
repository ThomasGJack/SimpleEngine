//! Phase 179 : objets menés par un essai de physique de référence.

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// Objet, ou caméra, d'un essai de physique de référence (`se_trials`).
///
/// L'essai lui applique ce que la gravité, l'air et l'eau ne font pas seuls : une poussée
/// chronométrée (« 04 »), une aile et une hélice (« 09 » et « 10 »). Une caméra suit l'avion.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhysicsTrial {
    /// Numéro de l'essai.
    pub trial: String,
    /// Temps écoulé depuis le départ (s).
    #[serde(default)]
    pub time: f32,
}

impl PhysicsTrial {
    /// Objet de l'essai `trial`, au départ.
    #[must_use]
    pub fn new(trial: &str) -> Self {
        Self {
            trial: trial.to_owned(),
            time: 0.0,
        }
    }
}
