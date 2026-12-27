//! Créatures qui apprennent à marcher (phase 177).
//!
//! Un corps décrit par une phrase ([`describe()`]) ou dessiné devient un squelette articulé dans la
//! physique du jeu, avec des masses et des muscles plausibles ([`rig`]). Un petit cerveau
//! `se_brain`, le même pour chaque patte, apprend en simulation à tenir debout, avancer, tourner
//! et se relever ([`train`]). Aucune animation n'est enregistrée.

pub mod describe;
mod draw;
mod gait;
mod lessons;
mod pilot;
mod plan;
mod rig;
pub mod school;
mod script;
pub mod skin;
mod system;
pub mod train;

pub use describe::{Described, describe};
pub use draw::draw;
pub use gait::{BRAIN_RATE, Brains, Command, Mind, Stance, brain_spec, check_brain, newborn};
pub use lessons::Lessons;
pub use plan::{Bend, CreaturePlan, Leg, MAX_LEGS, PLAN_VERSION};
pub use rig::{Felt, LegFelt, Rig};
pub use script::{install_script_api, push, state_json};
pub use system::{
    CreatureBody, CreatureLife, CreatureWalk, Creatures, innate, install_creatures,
    register_creature_components, untaught,
};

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
