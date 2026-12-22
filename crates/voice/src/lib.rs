//! Voix de SimpleEngine (phase 36).
//!
//! - [`codec`] : trames de 20 ms à 16 kHz, codec Opus en Rust (`ruopus`, phase 130).
//! - [`quality`] : comparaison mesurée d'Opus et de l'ancien codec ([`adpcm`]).
//! - [`frame`] : trames montantes / descendantes (canal non fiable de `se_net`).
//! - [`router`] : routage serveur — proximité via la grille AOI, radio, téléphone, canaux,
//!   gain selon la distance, limite de voix par auditeur, mesures.
//! - [`mixer`] : mixage client avec effets radio / téléphone.
//! - [`synth`] : voix synthétiques (sinus) des bots et des tests.
//! - [`talk`] : voix du joueur, du son du micro aux trames à envoyer.
//! - [`config`] : `voice.toml` (rayon, courbe d'atténuation…).

pub mod adpcm;
pub mod codec;
pub mod config;
mod error;
pub mod frame;
pub mod mixer;
pub mod quality;
pub mod router;
pub mod synth;
pub mod talk;

pub use codec::{
    BITRATE, FRAME_MS, FRAME_SAMPLES, MAX_AUDIO_BYTES, SAMPLE_RATE, VoiceDecoder, VoiceEncoder, rms,
};
pub use config::{Attenuation, VOICE_CONFIG_VERSION, VoiceConfig};
pub use error::VoiceError;
pub use frame::{DownFrame, FLAG_CHANNEL, FLAG_RADIO, UpFrame, VoiceMode, gain_to_u8};
pub use mixer::{HeardVoice, MAX_QUEUE_MS, VoiceMixer};
pub use quality::{CodecCheck, CodecScore, check_codecs, speech};
pub use router::{VoiceMember, VoiceRouter, VoiceStats};
pub use synth::{BotVoices, bot_pitch, tone, tone_frame};
pub use talk::{MIC_RATES, Talker, VOICE_THRESHOLD};

/// Fréquence radio « 101.5 » (MHz) → kHz (101 500).
///
/// # Errors
/// Texte qui n'est pas un nombre entre 1 et 999 999 MHz.
pub fn parse_frequency(text: &str) -> Result<u32, VoiceError> {
    let mhz: f64 = text.trim().replace(',', ".").parse().map_err(|_| {
        VoiceError::Config(format!(
            "fréquence « {text} » illisible ; exemple : /radio 101.5"
        ))
    })?;
    if !(1.0..1_000_000.0).contains(&mhz) {
        return Err(VoiceError::Config(format!(
            "fréquence {mhz} MHz hors limites (1 à 999 999 MHz)"
        )));
    }
    Ok((mhz * 1000.0).round() as u32)
}
