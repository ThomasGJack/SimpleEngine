//! Couches (phase 34) : plusieurs mondes superposés sur le même serveur.
//!
//! Chaque entité répliquée appartient à une couche ([`Layer`], 0 par défaut, sans le
//! composant). Un spectateur (joueur ou bot) ne reçoit que les entités de **sa** couche : la
//! zone d'intérêt les filtre. Changer le composant d'une entité la fait disparaître pour
//! les spectateurs de l'ancienne couche et apparaître pour ceux de la nouvelle, sans
//! déconnexion (intérieur d'une maison, phase de quête, instance légère…).

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// Couche d'une entité répliquée (absente = couche 0, le monde commun).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Layer(pub u32);

/// Couche commune (entités sans composant [`Layer`]).
pub const DEFAULT_LAYER: u32 = 0;
