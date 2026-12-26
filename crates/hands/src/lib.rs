//! Mains qui saisissent (phase 201) : choisir une prise pour n'importe quel objet, fermer les
//! doigts dessus sans le traverser, le tenir avec une vraie force, le donner, le lancer.
//!
//! Aucun point d'attache à placer : la forme du modèle, sa masse et son nom suffisent.

pub mod catalog;
pub mod choice;
pub mod mesh;
pub mod plan;
pub mod poles;
pub mod sites;
pub mod skin;

pub use choice::Need;
pub use mesh::Mesh;
pub use plan::{Item, Plan, Search, Touch, plans};
pub use skin::HandSkin;
