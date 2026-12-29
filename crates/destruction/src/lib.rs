//! Destruction, corps mous et morceaux qui flottent (phase 119).
//!
//! - [`strength`] : quelle force casse un mur, une vitre ou un bloc, d'après sa matière réelle ;
//! - [`geometry`] et [`pattern`] : découpe en morceaux, identique chez le serveur et les
//!   clients ;
//! - [`soft`] et [`soft_mesh`] : objets déformables, par éléments finis ;
//! - [`authoring`] : créer, réparer, frapper et mesurer, pour le MCP, Luau et l'éditeur ;
//! - [`components`] : tout l'état, dans l'ECS.

pub mod authoring;
mod burden;
pub mod components;
pub mod fissure;
pub mod geometry;
pub mod ground;
pub mod lab;
pub mod pattern;
pub mod persist;
pub mod rebar;
pub mod soft;
pub mod soft_mesh;
pub mod step;
#[cfg(feature = "online")]
pub mod stream;
pub mod strength;
pub mod structure;
#[cfg(feature = "online")]
pub mod wire;

pub use authoring::{
    HitRequest, ObjectKind, ObjectRequest, Plan, SettingsRequest, SoftKind, SoftRequest,
    describe_state, hit, library, object_command, settings_command, soft_command,
};
pub use components::{
    Anchors, Breakable, Crack, CrackKind, CrackLook, Cut, DestructionSettings, Fissure, Fissures,
    Grain, LooseShard, REPLICATED, Rubble, RubbleShards, SmoothMotion, SoftBody, SoftShape,
    Straight, StructurePart, StructureWear, register_destruction_components,
};
pub use fissure::{Growth, Stroke, strokes};
pub use pattern::{AIDES, Pattern, Shard, half_extents, thinnest};
pub use soft::{DEFAULT_SOFT_MATTER, SoftMatter, Softs};
pub use soft_mesh::SoftMesh;
pub use step::{
    BreakReport, Fallen, RuinStats, Ruins, install_physics_with_destruction, pattern_of,
    resistance_of, weaken,
};
#[cfg(feature = "online")]
pub use stream::{DestructionReceiver, DestructionStream};
pub use strength::{Blow, Brittle, Failure, Impact, Resistance};
