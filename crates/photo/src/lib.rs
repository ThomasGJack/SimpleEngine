//! `se_photo` — phase 216 : une photo devient un objet du jeu.
mod error;
pub mod geom;
pub mod nets;
pub mod nn;
mod picture;
pub mod studio;
pub use error::PhotoError;
pub use picture::{Picture, WORK_SIZE, to_linear, to_srgb};
