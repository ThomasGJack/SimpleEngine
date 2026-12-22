//! Pièces d'une voiture.
//!
//! - [`details`] : volant, aiguilles, écrans et feux, animés d'après leur nom.
//! - [`parts`] : les pièces d'un modèle, d'après les noms de ses objets.

pub mod details;
pub mod parts;

pub use details::{Axle, Detail, Gauge, Lamp, Side};
pub use parts::{Layout, Named, Parts, Role};
