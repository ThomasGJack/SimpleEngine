//! Phase 165 : cible de l'aide à la visée.

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// Le joueur vise cette entité : l'aide à la visée, s'il l'a activée, ralentit sur elle et s'en
/// rapproche. Sans effet pour les autres joueurs, et jamais à travers un mur.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AimTarget {
    /// Rayon de la cible (m).
    pub radius: f32,
    /// Centre de la cible par rapport à l'entité (m) : le buste d'un personnage posé au sol.
    pub offset: [f32; 3],
    /// `false` : cible ignorée (ennemi à terre).
    pub enabled: bool,
}

impl Default for AimTarget {
    fn default() -> Self {
        Self {
            radius: 0.4,
            offset: [0.0; 3],
            enabled: true,
        }
    }
}
