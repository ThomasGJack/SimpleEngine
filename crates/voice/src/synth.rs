//! Voix synthétiques (sinus) pour les bots et les tests.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use crate::VoiceError;
use crate::codec::{FRAME_SAMPLES, SAMPLE_RATE, VoiceEncoder};

/// `count` échantillons d'un sinus de `freq` Hz et d'amplitude `amplitude`, à partir de
/// l'échantillon n° `start` (continuité d'une trame à l'autre).
#[must_use]
pub fn tone(freq: f32, amplitude: f32, start: u64, count: usize) -> Vec<f32> {
    let rate = f64::from(SAMPLE_RATE);
    (0..count as u64)
        .map(|i| {
            let t = (start + i) as f64 / rate;
            (amplitude as f64 * (std::f64::consts::TAU * f64::from(freq) * t).sin()) as f32
        })
        .collect()
}

/// Trame n° `seq` d'un sinus (voix d'un bot).
#[must_use]
pub fn tone_frame(freq: f32, amplitude: f32, seq: u64) -> Vec<f32> {
    tone(freq, amplitude, seq * FRAME_SAMPLES as u64, FRAME_SAMPLES)
}

/// Fréquence de la voix synthétique du bot `id` (entre 180 et 620 Hz, distincte par bot).
#[must_use]
pub fn bot_pitch(id: u32) -> f32 {
    180.0 + (id.wrapping_mul(37) % 45) as f32 * 10.0
}

/// Trames encodées des bots : chaque hauteur est encodée une fois, à mesure qu'elle parle, puis
/// tourne en boucle. Cent bots qui parlent ne coûtent rien au serveur après deux secondes.
#[derive(Default)]
pub struct BotVoices {
    voices: BTreeMap<u32, BotVoice>,
}

impl std::fmt::Debug for BotVoices {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BotVoices")
            .field("voices", &self.voices.len())
            .finish()
    }
}

struct BotVoice {
    /// Première trame demandée.
    start: u64,
    codec: VoiceEncoder,
    frames: Vec<Vec<u8>>,
}

/// Longueur de la boucle d'un bot (trames), soit une seconde.
const LOOP_FRAMES: u64 = 50;

impl BotVoices {
    /// Trame n° `seq` de la voix du bot `id`.
    ///
    /// # Errors
    /// Codec impossible à préparer.
    pub fn frame(&mut self, id: u32, seq: u64) -> Result<Vec<u8>, VoiceError> {
        let hz = bot_pitch(id) as u32;
        let voice = match self.voices.entry(hz) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => e.insert(BotVoice {
                start: seq,
                codec: VoiceEncoder::new()?,
                frames: Vec::new(),
            }),
        };
        // La première seconde ne se rejoue pas : le codec s'y installe.
        let elapsed = seq.saturating_sub(voice.start);
        let place = if elapsed < LOOP_FRAMES {
            elapsed
        } else {
            LOOP_FRAMES + elapsed % LOOP_FRAMES
        };
        for next in voice.frames.len() as u64..=place {
            let frame = voice.codec.encode(&tone_frame(hz as f32, 0.4, next))?;
            voice.frames.push(frame);
        }
        Ok(voice.frames[place as usize].clone())
    }
}
