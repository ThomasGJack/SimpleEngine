//! Créatures qui apprennent à marcher (phase 177).
//!
//! Un corps décrit par une phrase ([`describe()`]) ou dessiné devient un squelette articulé dans la
//! physique du jeu, avec des masses et des muscles plausibles ([`rig`]). Un petit cerveau
//! `se_brain`, le même pour chaque patte, apprend en simulation à tenir debout, avancer, tourner
//! et se relever ([`train`]). Aucune animation n'est enregistrée.

pub mod describe;
mod gait;
mod plan;
mod rig;
pub mod skin;
pub mod train;

pub use describe::{Described, describe};
pub use gait::{BRAIN_RATE, Brains, Command, Mind, Stance, brain_spec, check_brain, newborn};
pub use plan::{Bend, CreaturePlan, Leg, MAX_LEGS, PLAN_VERSION};
pub use rig::{Felt, LegFelt, Rig};

/// Ce qui empêche une créature d'exister.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CreatureError {
    /// Corps impossible.
    #[error("créature « {0} » : {1}")]
    Plan(String, String),
    /// Fichier illisible.
    #[error("fichier de créature illisible : {0}")]
    Json(String),
    /// Le cerveau ne convient pas.
    #[error("cerveau de créature : {0}")]
    Brain(String),
}
