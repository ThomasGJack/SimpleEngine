//! Bruit des véhicules calculé pendant le jeu : moteur, échappement, pneus, vent. Aucun fichier.

mod check;
mod design;
mod drive;
mod exhaust;
mod gas;
mod live;
mod synth;
mod tyres;
mod world;

pub use check::{
    EngineSoundCheck, SkidCheck, SoundPeak, TimbreCheck, check_engine_sound, check_skid,
    compare_bands, compare_played, compare_timbre, demo_drive, demo_skid, engine_orders, find_rpm,
    spectrum_peak, steady, third_octaves,
};
pub use design::{ENGINE_SOUND_PRESETS, EngineLayout, EngineSound, Fire, MAX_CYLINDERS};
pub use drive::{EarGearbox, EngineDrive, MotorFaults, TyreGround};
pub use exhaust::{Duct, Exhaust, Section, pipe_resonances, transmission_loss};
pub(crate) use live::{LiveData, LiveShared};
pub use synth::{MotorState, Synth};
pub use tyres::{TYRES, TyreNoise};
pub(crate) use world::{EngineVoices, heard};
