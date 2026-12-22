//! Physique 2D de SimpleEngine (phase 15).
//!
//! - [`Aabb`] : collisions de boîtes alignées sur les axes, maison, sans dépendance.
//! - [`RigidBody`] + [`Collider`] : corps simulés par `rapier2d`, côté serveur, à pas fixe,
//!   de façon déterministe (voir [`world`]).
//!
//! - [`RigidBody3d`] + [`Collider3d`] (phase 18) : même principe en 3D avec `rapier3d`
//!   ([`physics3d`]).
//!
//! Utilisation : `se_physics::install_physics(&mut engine, PhysicsConfig::default())?`.

pub mod aabb;
pub mod components;
mod contacts;
pub mod error;
pub mod glide;
pub mod ground3d;
pub mod physics3d;
pub mod touch;
pub mod world;

pub use aabb::{Aabb, AabbHits, SlideResult};
pub use components::{BodyKind, Collider, ColliderShape, RigidBody};
pub use error::PhysicsError;
pub use glide::{clear_between, stop_at_walls};
pub use ground3d::ground_height_3d;
pub use physics3d::{
    Collider3d, ColliderShape3d, DEFAULT_GRAVITY_3D, Physics3d, Physics3dConfig, Physics3dStats,
    RayHit3d, RayQuery3d, RigidBody3d, add_physics3d_systems, install_physics3d, physics3d_step,
    register_physics3d_components,
};
pub use touch::touch_point;
pub use world::{
    DEFAULT_GRAVITY, Physics, PhysicsConfig, add_physics_systems, install_physics, physics_step,
    register_physics_components,
};

/// Ré-export de `rapier2d` pour les requêtes avancées.
pub use rapier2d;
/// Ré-export de `rapier3d` pour les requêtes avancées.
pub use rapier3d;
