//! Mixage côté client : décode les trames reçues, applique le gain du serveur et l'effet du
//! mode (radio, téléphone), et additionne les voix en un flux mono 16 kHz à envoyer à
//! `se_audio` (flux PCM sur le bus `voice`).

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, VecDeque};

use crate::VoiceError;
use crate::codec::{FRAME_SAMPLES, SAMPLE_RATE, VoiceDecoder, rms};
use crate::frame::{DownFrame, VoiceMode};

/// Trames perdues que le décodeur sait inventer ; au-delà, un vrai silence.
const MAX_CONCEALED: u16 = 5;
/// Une voix muette plus longtemps que ce délai est oubliée, avec l'état de son décodeur (ms).
const FORGET_MS: u32 = 2_000;

/// Réserve constituée avant de faire entendre une voix (ms) : les paquets d'Internet n'arrivent
/// pas toutes les 20 ms pile.
pub const RESERVE_MS: u32 = 60;

/// Retard maximal gardé par voix (au-delà, les plus anciens échantillons sont jetés).
pub const MAX_QUEUE_MS: u32 = 200;

#[derive(Debug, Default)]
struct Filter {
    hp_prev_in: f32,
    hp_prev_out: f32,
    lp: f32,
}

impl Filter {
    /// Passe-bande grossier (≈ 400–2 500 Hz) + saturation douce : effet « talkie ».
    fn radio(&mut self, x: f32) -> f32 {
        let hp = 0.866 * (self.hp_prev_out + x - self.hp_prev_in);
        self.hp_prev_in = x;
        self.hp_prev_out = hp;
        self.lp += 0.33 * (hp - self.lp);
        (self.lp * 2.2).tanh() * 0.8
    }

    /// Passe-haut seul (téléphone, voix « fine »).
    fn phone(&mut self, x: f32) -> f32 {
        let hp = 0.922 * (self.hp_prev_out + x - self.hp_prev_in);
        self.hp_prev_in = x;
        self.hp_prev_out = hp;
        hp
    }
}

#[derive(Debug)]
struct Stream {
    decoder: VoiceDecoder,
    /// Numéro de la dernière trame décodée.
    last: Option<u16>,
    queue: VecDeque<f32>,
    /// Échantillons mixés depuis que la file est vide.
    idle: usize,
    /// `false` : la réserve se remplit, depuis `waited` échantillons.
    playing: bool,
    waited: usize,
    filter: Filter,
    gain: f32,
    mode: VoiceMode,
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
        let stream = match self.streams.entry(frame.speaker) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => e.insert(Stream {
                decoder: VoiceDecoder::new()?,
                last: None,
                queue: VecDeque::new(),
                idle: 0,
                playing: false,
                waited: 0,
                filter: Filter::default(),
                gain: 0.0,
                mode: frame.mode,
                level: 0.0,
            }),
        };
        let ahead = stream.last.map_or(1, |last| frame.seq.wrapping_sub(last));
        if ahead == 0 || ahead > u16::MAX / 2 {
            // Doublon, ou trame arrivée après la suivante : déjà remplacée.
            return Ok(());
        }
        let mut samples = Vec::with_capacity(FRAME_SAMPLES);
        if ahead <= MAX_CONCEALED + 1 {
            for _ in 1..ahead {
                samples.extend(stream.decoder.conceal()?);
            }
        }
        samples.extend(stream.decoder.decode(&frame.audio)?);
        stream.last = Some(frame.seq);
        stream.idle = 0;
        let gain = frame.gain_f32();
        stream.gain = gain;
        stream.mode = frame.mode;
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
            .filter(|(_, s)| !s.queue.is_empty())
            .map(|(speaker, s)| HeardVoice {
                speaker: *speaker,
                gain: s.gain,
                mode: s.mode,
                level: s.level,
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

    /// Produit `count` échantillons mixés (16 kHz mono, −1.0 à 1.0) ; les voix muettes depuis
    /// deux secondes sont oubliées.
    pub fn mix(&mut self, count: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; count];
        let reserve = (SAMPLE_RATE * RESERVE_MS / 1000) as usize;
        for stream in self.streams.values_mut() {
            if stream.queue.is_empty() {
                stream.idle += count;
                continue;
            }
            // Une phrase très courte ne remplit pas la réserve : elle part après le même délai.
            if !stream.playing && stream.queue.len().max(stream.waited) < reserve {
                stream.waited += count;
                continue;
            }
            stream.playing = true;
            for (o, s) in out
                .iter_mut()
                .zip(stream.queue.drain(..count.min(stream.queue.len())))
            {
                *o += s;
            }
            if stream.queue.is_empty() {
                stream.playing = false;
                stream.waited = 0;
            }
        }
        let forget = (SAMPLE_RATE * FORGET_MS / 1000) as usize;
        self.streams.retain(|_, s| s.idle < forget);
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
    use crate::codec::VoiceEncoder;
    use crate::frame::gain_to_u8;
    use crate::synth::tone_frame;

    /// Un ton de `count` trames, encodé d'une traite.
    fn talk(speaker: u32, gain: f32, mode: VoiceMode, count: u16) -> Vec<DownFrame> {
        let mut codec = VoiceEncoder::new().unwrap();
        (0..count)
            .map(|seq| DownFrame {
                speaker,
                seq,
                mode,
                gain: gain_to_u8(gain),
                audio: codec
                    .encode(&tone_frame(400.0, 0.5, u64::from(seq)))
                    .unwrap(),
            })
            .collect()
    }

    fn hear(frames: &[DownFrame]) -> Vec<f32> {
        let mut mixer = VoiceMixer::new();
        let mut out = Vec::new();
        // Trois trames d'avance : la réserve.
        for (i, f) in frames.iter().enumerate() {
            mixer.push(f).unwrap();
            assert_eq!(mixer.heard()[0].mode, f.mode);
            if i >= 3 {
                out.extend(mixer.mix(mixer.buffered() - 3 * FRAME_SAMPLES));
            }
        }
        out.extend(mixer.mix(mixer.buffered()));
        assert_eq!(mixer.buffered(), 0);
        assert!(mixer.heard().is_empty());
        out
    }

    #[test]
    fn gain_scales_the_mix() {
        let a = rms(&hear(&talk(1, 1.0, VoiceMode::Proximity, 10)));
        let b = rms(&hear(&talk(1, 0.25, VoiceMode::Proximity, 10)));
        assert!((b / a - 0.25).abs() < 0.02, "{a} {b}");
        assert!(rms(&hear(&talk(2, 1.0, VoiceMode::Radio, 10))) > 0.05);
    }

    #[test]
    fn a_lost_frame_is_filled_and_a_late_one_ignored() {
        let mut frames = talk(1, 1.0, VoiceMode::Proximity, 20);
        let whole = hear(&frames);
        let lost = frames.remove(12);
        let patched = hear(&frames);
        assert_eq!(patched.len(), whole.len(), "la durée est gardée");
        let hole = rms(&patched[12 * FRAME_SAMPLES..13 * FRAME_SAMPLES]);
        assert!(hole > 0.3 * rms(&whole), "trou comblé : {hole}");
        frames.push(lost);
        assert_eq!(hear_late(&frames), whole.len());
    }

    /// Trames envoyées toutes les 20 ms, reçues avec jusqu'à 40 ms de retard : la voix ne se
    /// hache pas.
    #[test]
    fn uneven_arrivals_do_not_chop_the_voice() {
        let frames = talk(1, 1.0, VoiceMode::Proximity, 100);
        let late = |i: usize| [0, 25, 10, 40, 0, 35, 5][i % 7];
        let mut mixer = VoiceMixer::new();
        let mut next = 0;
        let mut out = Vec::new();
        for ms in (0..2_000).step_by(10) {
            while next < frames.len() && next * 20 + late(next) <= ms {
                mixer.push(&frames[next]).unwrap();
                next += 1;
            }
            out.push(rms(&mixer.mix(FRAME_SAMPLES / 2)));
        }
        let start = out.iter().position(|v| *v > 0.1).unwrap();
        assert!(start <= 9, "la voix attend {} ms", start * 10);
        let holes = out[start + 1..].iter().filter(|v| **v < 0.1).count();
        assert_eq!(holes, 0, "voix hachée");
    }

    #[test]
    fn a_very_short_word_is_still_heard() {
        let mut mixer = VoiceMixer::new();
        mixer
            .push(&talk(1, 1.0, VoiceMode::Proximity, 1)[0])
            .unwrap();
        let heard: Vec<f32> = (0..10).flat_map(|_| mixer.mix(FRAME_SAMPLES)).collect();
        assert!(rms(&heard) > 0.02);
        assert_eq!(mixer.buffered(), 0);
    }

    fn hear_late(frames: &[DownFrame]) -> usize {
        let mut mixer = VoiceMixer::new();
        let mut total = 0;
        for f in frames {
            // Au-delà de 200 ms d'attente, le plus ancien serait jeté.
            mixer.push(f).unwrap();
            if mixer.buffered() > 5 * FRAME_SAMPLES {
                total += mixer.mix(FRAME_SAMPLES).len();
            }
        }
        total + mixer.mix(mixer.buffered()).len()
    }

    #[test]
    fn a_silent_voice_is_forgotten() {
        let mut mixer = VoiceMixer::new();
        mixer
            .push(&talk(1, 1.0, VoiceMode::Proximity, 1)[0])
            .unwrap();
        for _ in 0..120 {
            mixer.mix(FRAME_SAMPLES);
        }
        assert!(mixer.streams.is_empty());
    }
}
