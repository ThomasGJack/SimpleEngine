//! `se_photo` — phase 216 : une photo devient un objet du jeu.
pub mod chain;
pub mod cut;
mod error;
pub mod geom;
pub mod guess;
pub mod know;
pub mod nets;
pub mod nn;
mod picture;
pub mod shape;
pub mod skin;
pub mod studio;
pub use error::PhotoError;
pub use picture::{Picture, WORK_SIZE, to_linear, to_srgb};
