//! Sable, neige et boue en volume (phase 176).
//!
//! [`Heap`] calcule la matière par points matériels, sur le processeur : c'est la référence, juste
//! et déterministe. On lui donne une [`Matter`], des grains ([`Heap::fill`] ou [`Heap::grains`]),
//! le décor et les solides qui la touchent ; [`Heap::advance`] rend l'effort reçu par chacun.
//! [`laws`] la compare aux lois et aux mesures connues ; [`trials`] y fait marcher une personne et
//! rouler une roue, et relève ce que le sol leur rend.

pub mod authoring;
pub mod bed;
pub mod bench;
mod felt;
mod field;
mod heap;
pub mod laws;
mod matter;
pub mod soil;
mod solid;
#[cfg(any(not(target_arch = "wasm32"), target_os = "wasi"))]
pub mod stream;
pub mod trials;

pub use bed::{Bed, Stack};
pub use felt::{Felt, FeltBy, GroundFelt, describe_felt};
pub use field::{GroundBed, install_loose_ground, is_bare, loose_ground_step};
pub use heap::{Grain, Heap, PER_CELL};
pub use matter::{Matter, Nature, Strain};
pub use soil::{Footing, Sinking, Soil, Tread};
pub use solid::{Ground, Push, Shape, Solid};
