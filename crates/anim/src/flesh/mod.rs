//! Phase 181 : la chair. Une couche molle entre les os et la peau, relevée sur le modèle
//! lui-même ([`skin`]), qui amortit les chocs du corps physique ([`pads`]).
//!
//! Rien n'est à préparer : tout personnage dont les os portent les noms du moteur (ou ceux de
//! Mixamo) reçoit sa chair au chargement, déduite de sa peau et de son squelette.

pub mod field;
pub mod pads;
pub mod skin;

pub use field::{Build, FleshBody};
pub use pads::{ImpactSample, ImpactTrace, Impulses};
pub use skin::{BodySkin, BoneSkin};
