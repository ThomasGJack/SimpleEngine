//! Voiture réaliste (phase 118), simulée pièce par pièce : pneus, suspension, freins,
//! moteur, embrayage, boîte, différentiels, aérodynamique, carburant et dégâts.
//!
//! - [`params`] : réglages en unités réelles, modèles prêts à l'emploi ;
//! - [`tyre`] : effort d'un pneu selon son glissement, sa charge, sa température, son usure ;
//! - [`rubber`] : pneu mesuré : chaleur, usure par bande, fin de vie (phase 207) ;
//! - [`engine`] : couple moteur, rapports, passages de vitesse ;
//! - [`sim`] : corps rigide à six degrés de liberté, en sous-pas de 2,5 à 12,5 ms
//!   que chaque roue choisit ;
//! - [`bench`] : banc d'essai (accélération, freinage, virage, freins chauds).

pub mod bench;
pub mod corner;
pub mod engine;
pub mod params;
pub mod reference;
mod road;
pub mod rubber;
pub mod sim;
pub mod state;
pub mod tyre;
pub mod tyre_bench;

pub use corner::WheelReading;
pub use params::{PRESETS, RealCarParams};
pub use rubber::Rubber;
pub use state::{CarState, WHEELS};
