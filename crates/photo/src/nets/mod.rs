//! Réseaux publiés, réécrits en Rust par-dessus [`crate::nn::Compute`].

mod birefnet;
mod siglip;
mod triposr;

pub use birefnet::Cutout;
pub use siglip::{Looker, SIGLIP_SIZE};
pub use triposr::{Guesser, Triplane};
pub(crate) use triposr::{RADIUS, SURFACE};
