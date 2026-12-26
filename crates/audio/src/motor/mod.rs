//! Bruit des véhicules calculé pendant le jeu : moteur, échappement, pneus, vent. Aucun fichier.

mod check;
mod design;
mod drive;
mod live;
mod synth;
mod tyres;
mod world;

pub use check::{
    EngineSoundCheck, SkidCheck, SoundPeak, check_engine_sound, check_skid, demo_drive, demo_skid,
    engine_orders, spectrum_peak,
};
pub use design::{ENGINE_SOUND_PRESETS, EngineLayout, EngineSound, MAX_CYLINDERS};
pub use drive::{EarGearbox, EngineDrive, MotorFaults, TyreGround};
pub(crate) use live::{LiveData, LiveShared};
pub use synth::{MotorState, Synth};
pub use tyres::{TYRES, TyreNoise};
pub(crate) use world::{EngineVoices, heard};
