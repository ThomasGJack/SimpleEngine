//! `se_rope` — cordes, câbles, chaînes et ponts suspendus (phase 205).
#![forbid(unsafe_code)]

pub mod knot;
mod live;
pub mod matter;
pub mod mesh;
pub mod reeve;
pub mod skyline;
pub mod solid;
mod system;
pub mod web;

pub use system::{
    RopeReport, Ropes, install_ropes, law_of, ropes_after_physics, ropes_before_physics,
};
