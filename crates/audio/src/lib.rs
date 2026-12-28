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
pub mod bands;
mod bus;
mod check;
mod components;
pub mod contact;
#[cfg(feature = "device")]
mod device;
mod engine;
mod error;
mod geometry;
pub mod horn;
mod hrtf;
mod info;
mod limiter;
mod map;
mod microphone;
mod mixer;
pub mod motor;
mod music;
mod output;
mod propagation;
pub mod real;
mod relief;
mod reverb;
mod room;
mod settings;
mod shot;
mod spatial;
mod spectrum;
mod stream;
mod strip;
mod surface;
mod voice;

pub use acoustics::{
    Aabb, Acoustics, Ambience, Arrival, ArrivalKind, Crossing, HearOptions, Hearing, Listener,
    Obstacle, REVERB_PRESETS, ReverbParams, Source, WaterVolume, WayAround, Zone, reverb_preset,
    reverb_preset_names,
};
pub use bands::{BAND_HZ, BANDS, Bands, broadband_loss_db};
pub use bus::Bus;
pub use check::{
    DeviceCheck, DuckingCheck, MixCheck, MixCheckOptions, check_device_recovery, check_ducking,
    check_mix,
};
pub use components::{
    AUTO_PRESET, AudioEmitter, AudioListener, AudioOccluder, MusicTrigger, OCCLUDER_MATERIALS,
    ReverbZone, collect_acoustics, entity_pose, entity_pose_from, find_listener,
    find_listener_entity, is_wall, local_listener, refresh_acoustics, refresh_acoustics_from,
    register_audio_components,
};
#[cfg(feature = "device")]
pub use device::system_microphone;
pub use engine::{
    AudioEngine, AudioOutput, BusLevel, DEFAULT_MAX_REAL_VOICES, Listening, MixLevels, VoiceId,
    VoiceStats, volume_to_decibels,
};
pub use error::AudioError;
pub use geometry::Block;
pub use horn::{
    AirParts, DescribedHorn, HORN_PRESETS, Horn, HornCheck, HornDrive, HornKind, HornNote,
    HornSynth, check_horn, demo_horn, describe_horn,
};
pub use info::{DecodedSound, SoundInfo, decode_sound, sound_envelope, sound_info, sound_samples};
pub use limiter::{LimiterConfig, LimiterMeter, gain_to_db};
pub use map::{AudioMap, AudioMapOptions, MapPlane, render_audio_map};
pub use microphone::{InputFactory, InputSystem, MicSink, Microphone, SimulatedMicrophone};
pub use mixer::{
    BusConfig, DuckingConfig, MAX_BUS_GAIN, MAX_BUSES, MIXER_CONFIG_FILE, MIXER_CONFIG_VERSION,
    MixConfig, MixDirector, MixerConfig, WorldMix, load_mix_director,
};
pub use motor::{
    ENGINE_SOUND_PRESETS, EarGearbox, EngineDrive, EngineLayout, EngineSound, EngineSoundCheck,
    Exhaust, Fire, MotorFaults, SkidCheck, TYRES, TyreGround, TyreNoise, check_engine_sound,
    check_skid, demo_drive, demo_skid, engine_orders,
};
pub use music::{
    MUSIC_CONFIG_FILE, MUSIC_CONFIG_VERSION, MusicChange, MusicConfig, MusicDirector, MusicState,
};
pub use output::{
    DeviceInfo, DeviceStatus, MixSource, OutputFactory, OutputStream, OutputSystem, OutputTimings,
    SimulatedOutput,
};
pub use relief::{
    BlindSound, DoorCheck, LocalizationCheck, MotionCheck, PositionCue, ReliefCheck, RoomCheck,
    check_door, check_localization, check_motion, check_position_cues, check_relief, check_room,
    render_ears, write_blind_test, write_wav,
};
pub use room::RoomSound;
pub use settings::{AUDIO_SETTINGS_VERSION, AudioSettings};
pub use spatial::{
    AudioMonitor, ListeningChoice, SpatialAudio, SpatialReport, drive_music, emitter_source,
    hear_all, load_music_director,
};
pub use surface::{DOOR_GAP, PLAIN_WALL_DB, Surface};
