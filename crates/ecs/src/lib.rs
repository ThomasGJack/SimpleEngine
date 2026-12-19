//! `se_ecs` — composants de base de SimpleEngine et leur sérialisation.
//!
//! Phase 2 : `bevy_ecs` (seul, sans Bevy complet), composants [`Transform`], [`Sprite`],
//! [`Name`] et [`ComponentRegistry`], qui fait le lien entre un nom de composant
//! (celui écrit dans les fichiers `.sescene`) et son type Rust.
//!
//! Ce crate ne dépend d'aucune brique graphique : le serveur headless l'utilise tel quel.

mod components;
mod error;
mod registry;

pub use bevy_ecs;
pub use components::{Name, Sprite, SpriteFilter, Transform};
pub use error::EcsError;
pub use registry::{ComponentRegistry, SerializedComponents};
