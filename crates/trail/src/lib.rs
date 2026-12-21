//! Sillage (phase 85) : enregistrer et rejouer des trajets pour les missions et les
//! poursuites — véhicules, PNJ, hélicoptères, caméras de cinématique.
//!
//! - [`file`] : format `.setrail` (JSON versionné, un échantillon par tick : position,
//!   rotation, vitesse, entrées), trajets générés par points de passage (IA, éditeur).
//! - [`components`] : `TrailPlayback` (relecture : `exact`, `inputs`, `mixed`),
//!   `TrailRecorder` (enregistrement), `TrailObstacle` (contourné en mode mixte).
//! - [`systems`] : pas fixe déterministe au serveur ; le mode mixte suit le trajet,
//!   s'écarte d'un obstacle puis rejoint le trajet.
//! - [`library`] : trajets lus une fois depuis les assets.

pub mod components;
pub mod error;
pub mod file;
pub mod library;
pub mod systems;

pub use components::{
    TrailMode, TrailObstacle, TrailPlayback, TrailRecorder, TrailStatus, register_trail_components,
};
pub use error::TrailError;
pub use file::{
    TRAIL_EXTENSION, TRAIL_VERSION, TrailFile, TrailInputs, TrailKind, TrailSample, lerp_degrees,
    wrap_angle,
};
pub use library::{LoadedTrail, TrailLibrary};
pub use systems::{
    AVOID_MARGIN, LOOKAHEAD_MIN, LOOKAHEAD_SECONDS, finish_recording, install, playback_system,
    record_system, trail_system,
};
