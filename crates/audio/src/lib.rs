//! Audio de SimpleEngine (`kira`) : trois bus réglables séparément (musique, effets, UI).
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

mod engine;
mod error;
mod info;
mod settings;

pub use engine::{AudioEngine, AudioOutput, Bus, volume_to_decibels};
pub use error::AudioError;
pub use info::{SoundInfo, sound_envelope, sound_info};
pub use settings::{AUDIO_SETTINGS_VERSION, AudioSettings};
