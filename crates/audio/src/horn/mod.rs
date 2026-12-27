//! Avertisseurs calculés pendant le jeu (phase 227) : klaxons, trompes à air, sirènes de navire.
//! Chaque pièce (bobine, membrane, pavillon, air comprimé) est simulée ; aucun fichier.

mod check;
mod describe;
mod design;
mod live;
mod synth;
mod world;

pub use check::{HornCheck, check_horn, demo_horn};
pub use describe::{DescribedHorn, describe_horn};
pub use design::{AirParts, HORN_PRESETS, Horn, HornKind, HornNote, MAX_NOTES};
pub(crate) use live::{HornData, HornShared};
pub use synth::HornSynth;
pub use world::HornDrive;
pub(crate) use world::{Honk, HornVoices, source};
