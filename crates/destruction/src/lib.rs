//! Destruction, corps mous et morceaux qui flottent (phase 119).
//!
//! - [`strength`] : quelle force casse un mur, une vitre ou un bloc, d'après sa matière réelle ;
//! - [`geometry`] et [`pattern`] : découpe en morceaux, identique chez le serveur et les
//!   clients ;
//! - [`components`] : tout l'état, dans l'ECS.

pub mod components;
pub mod geometry;
pub mod pattern;
pub mod step;
pub mod strength;

pub use components::{
    Anchors, Breakable, DestructionSettings, LooseShard, REPLICATED, Rubble, RubbleShards,
    SoftBody, SoftShape, register_destruction_components,
};
pub use pattern::{Pattern, Shard, half_extents, thinnest};
pub use step::{
    BreakReport, RuinStats, Ruins, install_physics_with_destruction, resistance_of, weaken,
};
pub use strength::{Brittle, Failure, Impact, Resistance};
