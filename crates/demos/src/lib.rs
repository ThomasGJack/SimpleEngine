//! Démos techniques du site : de petites scènes de SimpleEngine simulées et dessinées dans le
//! navigateur, sans serveur. Chaque démo est un [`Stage`] : un monde du moteur, des gestes, des
//! réglages et quelques chiffres mesurés.
//!
//! La simulation tourne aussi en natif (`cargo test -p se_demos`) ; seul `page` (wasm32) dessine.
//! Construction de la page : `scripts/demos-navigateur.sh`.

pub mod bricks;
pub mod crowd;
pub mod demolition;
pub mod fire;
pub mod stage;
pub mod wind;

#[cfg(target_arch = "wasm32")]
mod page;

pub use stage::{Ray, Rig, Stage, open};
