//! Bruit des véhicules calculé pendant le jeu : moteur, échappement, pneus, vent. Aucun fichier.

mod check;
mod design;
mod drive;
mod live;
mod synth;
mod world;

pub use check::{
    EngineSoundCheck, SoundPeak, check_engine_sound, demo_drive, engine_orders, spectrum_peak,
};
pub use design::{ENGINE_SOUND_PRESETS, EngineLayout, EngineSound, MAX_CYLINDERS};
pub use drive::{EarGearbox, EngineDrive, TyreGround};
pub(crate) use live::{LiveData, LiveShared};
pub use synth::{MotorState, Synth};
pub(crate) use world::{EngineVoices, heard};
