//! Le corps VR d'un joueur : tête et mains dans le monde (composant répliqué) et message
//! envoyé par le client chaque tick.

use bevy_ecs::prelude::Component;
use glam::Vec3;
use se_ecs::{ComponentRegistry, EcsError};
use serde::{Deserialize, Serialize};

use crate::{Hand, XrPose};

/// Sorte des messages de pose (`ClientMessage::Extension`).
pub const RIG_MESSAGE_KIND: &str = "xr_rig";
/// Sorte des messages d'interaction d'un joueur PC (`use` : prendre / donner).
pub const USE_MESSAGE_KIND: &str = "xr_use";
/// Distance maximale tête / mains ↔ avatar acceptée par le serveur (m).
pub const MAX_RIG_DISTANCE: f32 = 2.5;

/// Tête et mains d'un joueur VR dans le monde, posées par le serveur (après validation)
/// et répliquées : les autres joueurs voient où il regarde et ce que font ses mains.
#[derive(Component, Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct XrRig {
    /// Tête.
    pub head: XrPose,
    /// Mains (gauche, droite).
    pub hands: [XrPose; 2],
    /// Poignées serrées (gauche, droite).
    pub grips: [bool; 2],
    /// Tick client du dernier message appliqué.
    pub tick: u32,
}

impl XrRig {
    /// Pose d'une main.
    #[must_use]
    pub fn hand(&self, hand: Hand) -> &XrPose {
        &self.hands[hand.index()]
    }
}

/// Message du client VR (chaque tick) : poses relatives à l'avatar (déjà tournées par la
/// rotation par crans), poignées, téléportation demandée.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RigMessage {
    /// Tick client.
    pub tick: u32,
    /// Tête, relative à l'avatar.
    pub head: XrPose,
    /// Mains, relatives à l'avatar.
    pub hands: [XrPose; 2],
    /// Poignées (0 à 1).
    pub grip: [f32; 2],
    /// Point du monde où se téléporter (validé par le serveur).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub teleport: Option<Vec3>,
}

/// Message d'un joueur PC : bouton « use » (prendre l'objet tendu par un joueur VR ou posé
/// près de lui, ou donner celui qu'il porte à une main VR tendue).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UseMessage {
    /// Numéro du message chez le client.
    pub seq: u32,
}

/// Enregistre « XrRig », « Grabbable » et « Held ». Sans effet s'ils le sont déjà.
///
/// # Errors
/// Nom déjà pris par un autre composant.
pub fn register_xr_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if registry.contains("XrRig") {
        return Ok(());
    }
    registry.register::<XrRig>("XrRig")?;
    registry.register::<crate::Grabbable>("Grabbable")?;
    registry.register::<crate::Held>("Held")?;
    Ok(())
}

/// Composants VR à répliquer (à ajouter au `ReplicationRegistry` du serveur).
pub const XR_REPLICATED: [&str; 2] = ["XrRig", "Held"];
