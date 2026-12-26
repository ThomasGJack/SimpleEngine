//! Sable, neige et boue en volume (phase 176).
//!
//! [`Heap`] calcule la matière par points matériels, sur le processeur : c'est la référence, juste
//! et déterministe. On lui donne une [`Matter`], des grains ([`Heap::fill`] ou [`Heap::grains`]),
//! le décor et les solides qui la touchent ; [`Heap::advance`] rend l'effort reçu par chacun.
//! [`laws`] la compare aux lois et aux mesures connues ; [`trials`] y fait marcher une personne et
//! rouler une roue, et relève ce que le sol leur rend.

mod heap;
pub mod laws;
mod matter;
mod solid;
pub mod trials;

pub use heap::{Grain, Heap, PER_CELL};
pub use matter::{Matter, Nature, Strain};
pub use solid::{Ground, Push, Shape, Solid};
