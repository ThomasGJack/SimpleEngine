//! Mixage côté client : décode les trames reçues, applique le gain du serveur et l'effet du
//! mode (radio, téléphone), et additionne les voix en un flux mono 8 kHz à envoyer à
//! `se_audio` (flux PCM sur le bus effets).

use std::collections::{BTreeMap, VecDeque};

use crate::VoiceError;
use crate::codec::{AdpcmCodec, SAMPLE_RATE, rms};
use crate::frame::{DownFrame, VoiceMode};

/// Retard maximal gardé par voix (au-delà, les plus anciens échantillons sont jetés).
pub const MAX_QUEUE_MS: u32 = 200;

#[derive(Debug, Default)]
struct Filter {
    hp_prev_in: f32,
    hp_prev_out: f32,
    lp: f32,
}

impl Filter {
    /// Passe-bande grossier (≈ 400–2 500 Hz à 8 kHz) + saturation douce : effet « talkie ».
    fn radio(&mut self, x: f32) -> f32 {
        let hp = 0.75 * (self.hp_prev_out + x - self.hp_prev_in);
        self.hp_prev_in = x;
        self.hp_prev_out = hp;
        self.lp += 0.55 * (hp - self.lp);
        (self.lp * 2.2).tanh() * 0.8
    }

    /// Passe-haut seul (téléphone, voix « fine »).
    fn phone(&mut self, x: f32) -> f32 {
        let hp = 0.85 * (self.hp_prev_out + x - self.hp_prev_in);
        self.hp_prev_in = x;
        self.hp_prev_out = hp;
        hp
    }
}

#[derive(Debug, Default)]
struct Stream {
    queue: VecDeque<f32>,
    filter: Filter,
    gain: f32,
    mode: Option<VoiceMode>,
    level: f32,
}

/// Ce que le joueur entend d'une voix (overlay, outils, tests).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeardVoice {
    /// Orateur.
    pub speaker: u32,
    /// Gain appliqué (0.0 à 1.0).
    pub gain: f32,
    /// Mode.
    pub mode: VoiceMode,
    /// Niveau RMS de la dernière trame après gain et effet.
    pub level: f32,
}

/// Mixeur de voix du client.
#[derive(Debug, Default)]
pub struct VoiceMixer {
    streams: BTreeMap<u32, Stream>,
    frames: u64,
}

impl VoiceMixer {
    /// Mixeur vide.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Ajoute une trame (charge utile reçue de `se_net`, sans l'octet de type).
    ///
    /// # Errors
    /// Trame tronquée ou mode inconnu.
    pub fn push_bytes(&mut self, bytes: &[u8]) -> Result<(), VoiceError> {
        let frame = DownFrame::decode(bytes)?;
        self.push(&frame)
    }

    /// Ajoute une trame décodée.
    ///
    /// # Errors
    /// Audio illisible.
    pub fn push(&mut self, frame: &DownFrame) -> Result<(), VoiceError> {
        let samples = AdpcmCodec::decode_frame(&frame.audio)?;
        let stream = self.streams.entry(frame.speaker).or_default();
        let gain = frame.gain_f32();
        stream.gain = gain;
        stream.mode = Some(frame.mode);
        let mut processed = Vec::with_capacity(samples.len());
        for s in samples {
            let x = match frame.mode {
                VoiceMode::Radio => stream.filter.radio(s),
                VoiceMode::Phone => stream.filter.phone(s),
                VoiceMode::Proximity | VoiceMode::Channel => s,
            };
            processed.push(x * gain);
        }
        stream.level = rms(&processed);
        stream.queue.extend(processed);
        let max = (SAMPLE_RATE * MAX_QUEUE_MS / 1000) as usize;
        while stream.queue.len() > max {
            stream.queue.pop_front();
        }
        self.frames += 1;
        Ok(())
    }

    /// Trames reçues depuis le début.
    #[must_use]
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Voix actuellement entendues (qui ont encore de l'audio en attente).
    #[must_use]
    pub fn heard(&self) -> Vec<HeardVoice> {
        self.streams
            .iter()
            .filter_map(|(speaker, s)| {
                Some(HeardVoice {
                    speaker: *speaker,
                    gain: s.gain,
                    mode: s.mode?,
                    level: s.level,
                })
            })
            .collect()
    }

    /// Échantillons en attente (le plus long des flux).
    #[must_use]
    pub fn buffered(&self) -> usize {
        self.streams
            .values()
            .map(|s| s.queue.len())
            .max()
            .unwrap_or(0)
    }

    /// Produit `count` échantillons mixés (8 kHz mono, −1.0 à 1.0) ; les voix épuisées sont
    /// oubliées.
    pub fn mix(&mut self, count: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; count];
        for stream in self.streams.values_mut() {
            for (o, s) in out
                .iter_mut()
                .zip(stream.queue.drain(..count.min(stream.queue.len())))
            {
                *o += s;
            }
        }
        self.streams.retain(|_, s| !s.queue.is_empty());
        for o in &mut out {
            // Limiteur doux : plusieurs voix fortes ne saturent pas.
            if o.abs() > 0.9 {
                *o = o.signum() * (0.9 + 0.1 * ((o.abs() - 0.9) * 10.0).tanh());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::FRAME_SAMPLES;
    use crate::frame::gain_to_u8;
    use crate::synth::tone_frame;

    fn down(speaker: u32, gain: f32, mode: VoiceMode) -> DownFrame {
        DownFrame {
            speaker,
            seq: 0,
            mode,
            gain: gain_to_u8(gain),
            audio: AdpcmCodec::encode_frame(&tone_frame(400.0, 0.5, 0)),
        }
    }

    #[test]
    fn gain_scales_the_mix() {
        let mut loud = VoiceMixer::new();
        loud.push(&down(1, 1.0, VoiceMode::Proximity)).unwrap();
        let mut quiet = VoiceMixer::new();
        quiet.push(&down(1, 0.25, VoiceMode::Proximity)).unwrap();
        let a = rms(&loud.mix(FRAME_SAMPLES));
        let b = rms(&quiet.mix(FRAME_SAMPLES));
        assert!((b / a - 0.25).abs() < 0.02, "{a} {b}");
        assert_eq!(loud.buffered(), 0);
        let mut radio = VoiceMixer::new();
        radio.push(&down(2, 1.0, VoiceMode::Radio)).unwrap();
        assert_eq!(radio.heard()[0].mode, VoiceMode::Radio);
        assert!(rms(&radio.mix(FRAME_SAMPLES)) > 0.05);
    }
}
