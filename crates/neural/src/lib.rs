//! `se_neural` — calculs appris (phase 213) : une petite IA à la place d'un calcul lourd.
//!
//! Le calcul exact donne des exemples ([`Examples`]) ; un réseau dense ([`Mlp`]) les apprend
//! ([`fit`]), en général dans une base réduite ([`Basis`]) ; le tout devient un fichier
//! `.selearned` ([`Learned`]) avec sa fiche ([`Card`]) : d'où viennent les données, l'erreur
//! mesurée et le domaine connu ([`Domain`]). Hors de ce domaine, le calcul exact reprend.
//!
//! Rien ici ne sert à ce qui décide du jeu : image et son seulement.

mod basis;
mod domain;
mod error;
mod examples;
#[cfg(feature = "gpu")]
pub mod gpu;
mod learned;
pub mod math;
mod mlp;
mod tensor;
mod train;

pub use basis::Basis;
pub use domain::Domain;
pub use error::NeuralError;
pub use examples::{Examples, Scaling};
pub use learned::{Card, LEARNED_VERSION, Learned, Work};
pub use mlp::{Mlp, MlpWork};
pub use tensor::{Dense, Matrix};
pub use train::{Epoch, Recipe, fit, rms};
