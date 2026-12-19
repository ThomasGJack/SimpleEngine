//! `se_ecs` — composants de base de SimpleEngine et leur sérialisation.
//!
//! Phase 2 : `bevy_ecs` (seul, sans Bevy complet), composants [`Transform`], [`Sprite`],
//! [`Name`] et [`ComponentRegistry`], qui fait le lien entre un nom de composant
//! (celui écrit dans les fichiers `.sescene`) et son type Rust.
//!
//! Phase 17 : composants 3D [`Transform3d`], [`Model3d`], [`Camera3d`], [`DirectionalLight`].
//!
//! Phase 33 : foules ([`CrowdSettings`], [`CrowdPriority`], [`CrowdOutfit`], [`CrowdStats`]).
//!
//! Ce crate ne dépend d'aucune brique graphique : le serveur headless l'utilise tel quel.

mod components;
mod components3d;
mod crowd;
mod error;
mod registry;

pub use bevy_ecs;
pub use components::{Name, Sprite, SpriteFilter, Transform};
pub use components3d::{Animator, Camera3d, DirectionalLight, Model3d, Transform3d};
pub use crowd::{
    CROWD_SETTINGS_FILE, CROWD_SETTINGS_VERSION, CrowdOutfit, CrowdPriority, CrowdPriorityLevel,
    CrowdSettings, CrowdStats,
};
pub use error::EcsError;
pub use registry::{ComponentRegistry, SerializedComponents};
