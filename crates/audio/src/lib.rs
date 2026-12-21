//! Audio de SimpleEngine (`kira`) : trois bus réglables séparément (musique, effets, UI),
//! audio spatial (distance, occlusion par les murs, réverbération par pièce) et musique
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
mod components;
mod engine;
mod error;
mod info;
mod map;
mod music;
mod settings;
mod spatial;

pub use acoustics::{
    Aabb, Acoustics, Ambience, Hearing, Listener, Obstacle, REVERB_PRESETS, ReverbParams, Source,
    Zone, reverb_preset, reverb_preset_names,
};
pub use components::{
    AudioEmitter, AudioListener, AudioOccluder, MusicTrigger, OCCLUDER_MATERIALS, ReverbZone,
    collect_acoustics, entity_pose, find_listener, register_audio_components,
};
pub use engine::{
    AudioEngine, AudioOutput, Bus, DEFAULT_MAX_REAL_VOICES, VoiceId, VoiceStats, volume_to_decibels,
};
pub use error::AudioError;
pub use info::{SoundInfo, sound_envelope, sound_info, sound_samples};
pub use map::{AudioMap, AudioMapOptions, MapPlane, render_audio_map};
pub use music::{
    MUSIC_CONFIG_FILE, MUSIC_CONFIG_VERSION, MusicChange, MusicConfig, MusicDirector, MusicState,
};
pub use settings::{AUDIO_SETTINGS_VERSION, AudioSettings};
pub use spatial::{
    SpatialAudio, SpatialReport, drive_music, emitter_source, hear_all, load_music_director,
};
