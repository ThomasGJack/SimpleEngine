//! `se_brain` — mini IA locales : de petits réseaux de neurones (« cerveaux ») qui
//! perçoivent le monde par des **sens**, décident sur CPU et agissent par des **actions**.
//!
//! - Format `.sebrain` (TOML lisible) + poids `.sebrain.bin` vérifiés par empreinte.
//! - Réseaux MLP et GRU en Rust pur, poids `f32` ou `i8`, inférence déterministe.
//! - Composant [`Brain`] et système [`brain_step`] à pas fixe (20 Hz), niveau de détail,
//!   calcul réparti sur plusieurs fils sans changer le résultat.
//! - L'état (mémoire, décisions) vit dans l'ECS ; `brain.decide(entité)` en Luau.
//!
//! L'entraînement (imitation, renforcement) arrive en phase 67.

mod component;
mod error;
mod file;
mod library;
pub mod math;
mod net;
mod script;
mod spec;
mod system;

pub use component::{Brain, BrainFocus, BrainOutput, BrainVars, register_brain_components};
pub use error::{BrainError, BrainResult};
pub use file::{
    LoadedBrain, default_weights_name, export_brain, load_brain, save_brain, sha256_hex,
};
pub use library::BrainLibrary;
pub use net::{Dense, Gru, Matrix, Network, Scratch, WEIGHTS_MAGIC, WEIGHTS_VERSION};
pub use script::{decide_json, install_script_api};
pub use spec::{
    Action, Activation, BrainSpec, Lod, MAX_LAYER, MAX_RAYS, NearbyOf, NetKind, Precision,
    SEBRAIN_VERSION, Sense, Target,
};
pub use system::{
    BrainSettings, BrainStats, Decision, GRID_CELL, RAY_SAMPLES, apply_decisions, brain_step,
    decide_now, install_brains, write_output,
};
