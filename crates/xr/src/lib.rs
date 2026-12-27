//! Immersion (phase 84) : la réalité virtuelle dans SimpleEngine.
//!
//! - [`pose`] : poses suivies, vues et projections asymétriques par œil (rendu stéréo),
//!   disposition côte à côte.
//! - [`device`] : image du casque (tête, mains, manettes), interface [`XrDevice`], casque
//!   simulé, manettes VR branchées sur les actions `se_input`.
//! - [`comfort`] : réglages `xr.toml`, téléportation par arc, rotation par crans, vignette,
//!   mode assis.
//! - [`rig`] : corps VR répliqué (`XrRig`) et messages client → serveur.
//! - [`grab`] / [`server`] : saisie à la main, dons entre joueurs VR et PC, décidés par le
//!   serveur.
//! - [`client`] : une image du casque → vues stéréo, déplacement, message de pose.

pub mod client;
pub mod comfort;
pub mod device;
pub mod grab;
pub mod pose;
pub mod rig;
pub mod server;

use thiserror::Error;

pub use client::{XR_FAR, XR_NEAR, XrClient, XrUpdate, send_use};
pub use comfort::{
    Locomotion, SnapTurn, XR_SETTINGS_FILE, XR_SETTINGS_VERSION, XrSettings, smooth_move,
    teleport_target, vignette_amount,
};
pub use device::{
    BUTTON_MENU, BUTTON_PRIMARY, BUTTON_SECONDARY, BUTTON_STICK, ControllerState, Hand,
    PRESS_THRESHOLD, SimulatedHeadset, TrackedEye, XrDevice, XrFrame, apply_to_input,
};
pub use grab::{
    ByHand, CARRY_OFFSET, GIVE_REACH, Grabbable, Held, HoldSlot, USE_REACH, carry_position,
    may_fit_hand, nearest_within,
};
pub use pose::{
    DEFAULT_IPD, Eye, EyeFov, EyeView, Viewport, XrPose, eye_view, eye_views, side_by_side,
};
pub use rig::{
    MAX_RIG_DISTANCE, RIG_MESSAGE_KIND, RigMessage, USE_MESSAGE_KIND, UseMessage, XR_REPLICATED,
    XrRig, register_xr_components,
};
pub use server::{LOCAL_PLAYER, XrEvent, XrServer};

/// Erreur VR lisible.
#[derive(Debug, Error)]
pub enum XrError {
    /// Réglages `xr.toml` invalides.
    #[error("xr.toml : {0}")]
    Settings(String),
    /// Casque absent, runtime OpenXR introuvable, session perdue.
    #[error("casque VR : {0}")]
    Device(String),
}

/// Angle ramené dans ]−π, π].
#[must_use]
pub fn wrap(a: f32) -> f32 {
    let mut a = a % std::f32::consts::TAU;
    if a > std::f32::consts::PI {
        a -= std::f32::consts::TAU;
    } else if a <= -std::f32::consts::PI {
        a += std::f32::consts::TAU;
    }
    a
}
