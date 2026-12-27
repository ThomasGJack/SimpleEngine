//! `se_rope` — cordes, câbles, chaînes et ponts suspendus (phase 205).
#![forbid(unsafe_code)]

pub mod bridge;
pub mod knot;
mod live;
pub mod matter;
pub mod mesh;
pub mod reeve;
pub mod skyline;
pub mod solid;
mod spans;
mod system;
pub mod trials;
pub mod web;

pub use spans::{BridgeReport, Bridges};
pub use system::{Reel, RopeReport, Ropes, install_ropes, law_of, ropes_before_physics};
