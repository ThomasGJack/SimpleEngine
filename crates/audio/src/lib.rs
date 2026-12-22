//! Audio de SimpleEngine (`kira`) : console de mixage (bus libres, atténuations, réglages par
//! état du jeu, limiteur), reprise automatique de la carte son, audio spatial (distance, occlusion par les murs, réverbération par pièce) et musique
//! dynamique (états exploration / combat… avec fondus enchaînés).
//!
//! ```no_run
//! use se_audio::{AudioEngine, Bus};
//! # fn demo() -> Result<(), se_audio::AudioError> {
//! let mut audio = AudioEngine::new_or_silent()?;
//! audio.set_volume(Bus::Music, 0.5);
//! audio.play_music("assets/audio/theme.ogg")?;
//! audio.play(Bus::Effects, "assets/audio/bounce.ogg")?;
//! # Ok(()) }
//! ```
//!
//! Audio spatial : des composants ECS (`AudioListener`, `AudioEmitter`, `ReverbZone`,
//! `AudioOccluder`, `MusicTrigger`) décrivent la scène ; [`SpatialAudio::sync`] l'applique.

pub mod acoustics;
mod bus;
mod check;
mod components;
#[cfg(feature = "device")]
mod device;
mod engine;
mod error;
mod info;
mod limiter;
mod map;
mod mixer;
mod music;
mod output;
mod settings;
mod spatial;
mod strip;

pub use acoustics::{
    Aabb, Acoustics, Ambience, Hearing, Listener, Obstacle, REVERB_PRESETS, ReverbParams, Source,
    Zone, reverb_preset, reverb_preset_names,
};
pub use bus::Bus;
pub use check::{
    DeviceCheck, DuckingCheck, MixCheck, MixCheckOptions, check_device_recovery, check_ducking,
    check_mix,
};
pub use components::{
    AudioEmitter, AudioListener, AudioOccluder, MusicTrigger, OCCLUDER_MATERIALS, ReverbZone,
    collect_acoustics, collect_acoustics_from, entity_pose, entity_pose_from, find_listener,
    local_listener, register_audio_components,
};
pub use engine::{
    AudioEngine, AudioOutput, BusLevel, DEFAULT_MAX_REAL_VOICES, MixLevels, VoiceId, VoiceStats,
    volume_to_decibels,
};
pub use error::AudioError;
pub use info::{SoundInfo, sound_envelope, sound_info, sound_samples};
pub use limiter::{LimiterConfig, LimiterMeter, gain_to_db};
pub use map::{AudioMap, AudioMapOptions, MapPlane, render_audio_map};
pub use mixer::{
    BusConfig, DuckingConfig, MAX_BUS_GAIN, MAX_BUSES, MIXER_CONFIG_FILE, MIXER_CONFIG_VERSION,
    MixConfig, MixDirector, MixerConfig, load_mix_director,
};
pub use music::{
    MUSIC_CONFIG_FILE, MUSIC_CONFIG_VERSION, MusicChange, MusicConfig, MusicDirector, MusicState,
};
pub use output::{
    DeviceInfo, DeviceStatus, MixSource, OutputFactory, OutputStream, OutputSystem, OutputTimings,
    SimulatedOutput,
};
pub use settings::{AUDIO_SETTINGS_VERSION, AudioSettings};
pub use spatial::{
    AudioMonitor, SpatialAudio, SpatialReport, drive_music, emitter_source, hear_all,
    load_music_director,
};
