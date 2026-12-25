//! Sons comparés au réel (phase 195).
//!
//! [`analysis`] mesure un son : notes, durée de chacune, niveau, attaque, spectre.
//! [`objects`] tient des objets réels frappés en laboratoire et juge le calcul contre eux.
//! [`recording`] compare le calcul à un enregistrement du projet. [`blind`] fait deviner
//! lequel des deux est le vrai.
//!
//! Un enregistrement sert à juger et à régler une loi, jamais à être joué dans un jeu.

mod analysis;
mod blind;
mod objects;
mod recording;

pub use analysis::{Analysis, Clip, Comparison, Note, NotePair, analyse, compare};
pub use blind::{BlindTrial, Pair, REFERENCE_FOLDER, Side, find_pairs};
pub use objects::{MeasuredObject, NoteCheck, ObjectCheck, check_object, measured_objects};
pub use recording::{Recording, RecordingCheck, RecordingKind, check_recording};
