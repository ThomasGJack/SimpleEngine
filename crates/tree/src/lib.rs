//! Créateur d'arbres (phase 178).
//!
//! Une phrase (« un vieux sapin enneigé ») devient une [`Recipe`] : espèce, âge, saison, santé,
//! neige, vent dominant et graine. [`Recipe::grow`] calcule l'arbre : les branches se disputent la
//! lumière et la place, leur épaisseur suit ce qu'elles portent. La même recette donne le même
//! arbre sur toutes les machines.

mod bark;
mod cut;
mod foliage;
mod grow;
mod math;
mod mesh;
mod phrase;
mod recipe;
mod snow;
mod species;

pub use cut::{MODEL_PREFIX, Piece, Shape};
pub use grow::{Growth, Node};
pub use math::pick;
pub use mesh::{DISTANT_STEPS, Detail, Part, Picture, STEPS, Sway, TreeMesh, Vertex};
pub use recipe::{EXTENSION, Recipe, Season, TreeError, VERSION};
pub use species::{Bark, Habit, Leaf, Size, TREES, TreeKind, names, tree};
