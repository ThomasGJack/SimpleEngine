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

mod arena;
pub mod bench;
mod component;
mod error;
mod file;
mod grad;
mod library;
pub mod living;
pub mod machine;
pub use se_neural::math;
mod net;
pub mod online;
pub mod routine;
mod script;
mod spec;
mod system;
pub mod talk;
mod train;

pub use arena::{
    Arena, EVAL_SEED_OFFSET, Episode, GOAL_VAR, LuauReward, StepState, TRAIN_PATH, WalkMap,
    default_reward,
};
pub use component::{
    Brain, BrainFocus, BrainMotor, BrainOutput, BrainVars, register_brain_components,
};
pub use error::{BrainError, BrainResult};
pub use file::{
    LoadedBrain, default_weights_name, export_brain, load_brain, save_brain, sha256_hex,
};
pub use grad::{
    ActionTarget, FitReport, Sample, agreement, check_trainable, distill, imitate, outputs_for,
    targets_of,
};
pub use library::BrainLibrary;
pub use net::{BatchScratch, Dense, Gru, Matrix, Network, Scratch, WEIGHTS_MAGIC, WEIGHTS_VERSION};
pub use script::{decide_json, install_script_api, reload_json};
pub use spec::{
    Action, Activation, Algorithm, BrainSpec, Lod, MAX_LAYER, MAX_RAYS, NearbyOf, NetKind,
    Precision, SEBRAIN_VERSION, Sense, Target, TrainingSpec,
};
pub use system::{
    BrainSettings, BrainStats, Decision, GRID_CELL, RAY_SAMPLES, apply_decisions, brain_step,
    decide_now, install_brains, redecode, write_output,
};
pub use train::{
    BrainTrainer, CurvePoint, DEMO_VERSION, DemoFile, Environment, EvalReport, MakeEnv, TrainJob,
    TrainProgress, TrainState, evaluate, evaluate_custom, evaluate_unseen, load_demos, train,
    train_custom,
};
