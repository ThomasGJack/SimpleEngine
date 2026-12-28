//! Physique 2D de SimpleEngine (phase 15).
//!
//! - [`Aabb`] : collisions de boîtes alignées sur les axes, maison, sans dépendance.
//! - [`RigidBody`] + [`Collider`] : corps simulés par `rapier2d`, côté serveur, à pas fixe,
//!   de façon déterministe (voir [`world`]).
//!
//! - [`RigidBody3d`] + [`Collider3d`] (phase 18) : même principe en 3D avec `rapier3d`
//!   ([`physics3d`]).
//!
//! Phase 114 : **un seul monde physique 3D** ([`Physics3d`]) pour tout le moteur. Terrain,
//! bâtiments, personnages, véhicules, ragdolls et tirs s'y rencontrent, rangés par couches
//! ([`CollisionLayer`]) ; [`query3d`] est la seule API de rayons et de balayages, [`statics`]
//! reçoit le décor généré.
//!
//! Phase 115 : contrôleur de personnage ([`character`]) commun au serveur, aux bots et à la
//! prédiction des clients, en 3D ([`Physics3d::move_character`]) et en 2D
//! ([`Physics::move_character`]).
//!
//! Phase 116 : articulations ([`joints`]), formes convexes, maillages et formes composées
//! ([`shape2d`], [`shape3d`]), contacts par couple de vrais matériaux.
//!
//! Utilisation : `se_physics::install_physics(&mut engine, PhysicsConfig::default())?`.

/// Essai : petits mondes sur le fil appelant.
pub static ICI: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub mod aabb;
pub mod body_trials;
mod boxes;
pub mod bullets;
mod burden;
pub mod character;
mod character2d;
mod character3d;
pub mod climb;
mod column;
pub mod components;
mod contacts;
pub mod controller;
pub mod convert;
pub mod drag;
pub mod effort;
pub mod error;
mod family;
pub mod fit;
pub mod float;
mod gale;
pub mod glide;
pub mod ground3d;
pub mod join;
pub mod joints;
mod knocks;
pub mod layers;
pub mod leap;
pub mod load;
pub mod momentum;
pub mod near;
mod pairs;
pub mod physics3d;
pub mod points;
pub mod query3d;
pub mod reference;
mod report;
pub mod shape2d;
pub mod shape3d;
pub mod statics;
pub mod touch;
pub mod trek;
mod view;
mod walls;
mod workers;
pub mod world;
pub mod zones;

pub use aabb::{Aabb, AabbHits, SlideResult};
pub use bullets::{BulletImpact, BulletImpacts};
pub use burden::{Burden, show_gesture};
pub use character::{
    CharacterConfig, CharacterInput, CharacterPush, CharacterState, CharacterStep, CharacterView,
    CharacterWater,
};
pub use character3d::{SoilMap, WaterMap, character_blockers};
pub use climb::{Climb, ClimbKind, Climbable, WALL_SPEED};
pub use column::Column;
pub use components::{BodyKind, Collider, RigidBody};
pub use controller::CharacterController;
pub use drag::ImposedDrag;
pub use error::PhysicsError;
pub use fit::{FitKind, fit_shape};
pub use gale::WindStance;
pub use glide::{clear_between, stop_at_walls};
pub use ground3d::ground_height_3d;
pub use join::{JointEdit, add_joint, change_joint, joint_states, remove_joint};
pub use joints::{
    Joint2d, Joint3d, JointKind, JointLine, JointMotor, JointState, Joints2d, Joints3d,
};
pub use knocks::{ContactKnocks, Knock, Rub, Stance};
pub use layers::{CollisionLayer, CollisionMask};
pub use momentum::{CharacterMotion, turn_toward};
pub use near::{NearForm, NearPoint, NearSolid};
pub use physics3d::{
    Collider3d, DEFAULT_GRAVITY_3D, ExternalForce3d, Footing, KinematicMass, Physics3d,
    Physics3dConfig, Physics3dStats, PhysicsBudget, PhysicsDriver, Reaction, RigidBody3d,
    Scenery3d, SolverKind, add_physics3d_systems, flesh_depth, install_physics3d, physics3d_step,
    register_physics3d_components, with_flesh,
};
pub use points::Shared;
pub use query3d::{
    QueryFilter3d, RayHit3d, RayQuery3d, SOFT_PART, SweepHit3d, nearest_in, ray_in, ray_shape,
    sunk_in, surface_in,
};
pub use report::{body_report, plan_trek};
pub use shape2d::{ColliderShape, ShapePart};
pub use shape3d::{ColliderShape3d, Polyhedron, ShapePart3d};
pub use statics::{StaticCollider3d, StaticShape3d};
pub use touch::touch_point;
pub use trek::{Trek, TrekStatus};
pub use view::CollisionView;
pub use walls::{SolidShape, WallContact};
pub use workers::share;
pub use world::{
    DEFAULT_GRAVITY, Physics, PhysicsConfig, add_physics_systems, install_physics, physics_step,
    register_physics_components,
};
pub use zones::{GravityZone, GravityZones};

/// Ré-export de `rapier2d` pour les requêtes avancées.
pub use rapier2d;
/// Ré-export de `rapier3d` pour les requêtes avancées.
pub use rapier3d;
