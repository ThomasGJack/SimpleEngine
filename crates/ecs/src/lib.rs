//! `se_ecs` — composants de base de SimpleEngine et leur sérialisation.
//!
//! Phase 2 : `bevy_ecs` (seul, sans Bevy complet), composants [`Transform`], [`Sprite`],
//! [`Name`] et [`ComponentRegistry`], qui fait le lien entre un nom de composant
//! (celui écrit dans les fichiers `.sescene`) et son type Rust.
//!
//! Phase 17 : composants 3D [`Transform3d`], [`Model3d`], [`Camera3d`], [`DirectionalLight`].
//!
//! Phase 19 : [`RenderSettings`] (préréglage de qualité + surcharges des effets) et
//! [`RenderInfo`] (réglages effectifs, écrits par le rendu).
//!
//! Ce crate ne dépend d'aucune brique graphique : le serveur headless l'utilise tel quel.

mod components;
mod components3d;
mod error;
mod registry;
mod render_settings;

pub use bevy_ecs;
pub use components::{Name, Sprite, SpriteFilter, Transform};
pub use components3d::{Animator, Camera3d, DirectionalLight, Model3d, Transform3d};
pub use error::EcsError;
pub use registry::{ComponentRegistry, SerializedComponents};
pub use render_settings::{
    AntiAliasingMode, BloomOverride, ColorGradingOverride, DepthOfFieldOverride, ExposureOverride,
    MotionBlurOverride, RenderInfo, RenderQuality, RenderSettings, SimpleEffectOverride,
    SsaoOverride, SsrOverride, TonemapMode, VignetteOverride,
};
