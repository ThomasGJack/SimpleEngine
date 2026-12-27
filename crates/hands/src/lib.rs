//! Mains qui saisissent (phase 201) : choisir une prise pour n'importe quel objet, fermer les
//! doigts dessus sans le traverser, le tenir avec une vraie force, le donner, le lancer.
//!
//! Aucun point d'attache à placer : la forme du modèle, sa masse et son nom suffisent.

pub mod act;
pub mod catalog;
pub mod choice;
pub mod force;
pub mod haul;
pub mod live;
pub mod mesh;
pub mod order;
mod pick;
pub mod plan;
pub mod poles;
mod rank;
pub mod sites;
pub mod skin;
pub mod study;
pub mod trials;

pub use act::{HandEvents, hands_step, install_hands, register_hands};
pub use choice::Need;
pub use haul::{Haul, Stage, Way, liftable};
pub use live::{Act, Gentle, HANDS, HandEvent, Hands, Hold, Order, Side, Step, What, Work};
pub use mesh::Mesh;
pub use plan::{Item, Plan, Search, Touch, plans};
pub use skin::HandSkin;
pub use study::BuiltinShapes;
