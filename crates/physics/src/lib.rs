//! Physique 2D de SimpleEngine (phase 15).
//!
//! - [`Aabb`] : collisions de boîtes alignées sur les axes, maison, sans dépendance.
//! - [`RigidBody`] + [`Collider`] : corps simulés par `rapier2d`, côté serveur, à pas fixe,
//!   de façon déterministe (voir [`world`]).
//!
//! Utilisation : `se_physics::install_physics(&mut engine, PhysicsConfig::default())?`.

pub mod aabb;
pub mod components;
pub mod error;
pub mod world;

pub use aabb::{Aabb, AabbHits, SlideResult};
pub use components::{BodyKind, Collider, ColliderShape, RigidBody};
pub use error::PhysicsError;
pub use world::{
    DEFAULT_GRAVITY, Physics, PhysicsConfig, add_physics_systems, install_physics, physics_step,
    register_physics_components,
};

/// Ré-export de `rapier2d` pour les requêtes avancées.
pub use rapier2d;
