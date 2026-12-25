//! Voiture réaliste (phase 118), simulée pièce par pièce : pneus, suspension, freins,
//! moteur, embrayage, boîte, différentiels, aérodynamique, carburant et dégâts.
//!
//! - [`params`] : réglages en unités réelles, modèles prêts à l'emploi ;
//! - [`tyre`] : effort d'un pneu selon son glissement, sa charge, sa température, son usure ;
//! - [`engine`] : couple moteur, rapports, passages de vitesse ;
//! - [`sim`] : corps rigide à six degrés de liberté, en sous-pas de 2,5 ms ;
//! - [`bench`] : banc d'essai (accélération, freinage, virage, freins chauds).

pub mod bench;
pub mod engine;
pub mod params;
mod road;
pub mod sim;
pub mod state;
pub mod tyre;

pub use params::{PRESETS, RealCarParams};
pub use state::{CarState, WHEELS};
