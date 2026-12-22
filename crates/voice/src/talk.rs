//! Voix du joueur : échantillons du micro → trames montantes prêtes à envoyer.
//!
//! Le micro donne sa propre fréquence (48 kHz le plus souvent) ; la voix part à
//! [`SAMPLE_RATE`]. [`Talker`] rééchantillonne, découpe en trames de 20 ms et encode.

use std::f32::consts::PI;

use crate::codec::{FRAME_MS, FRAME_SAMPLES, SAMPLE_RATE, VoiceEncoder, rms};
use crate::frame::UpFrame;
use crate::{MAX_QUEUE_MS, VoiceError};

/// Fréquences de micro acceptées (Hz).
pub const MIC_RATES: std::ops::RangeInclusive<u32> = 8_000..=384_000;
/// Niveau (RMS) à partir duquel l'activation vocale laisse passer la voix.
pub const VOICE_THRESHOLD: f32 = 0.012;
/// L'activation vocale reste ouverte ce temps après le dernier mot, pour ne pas couper une
/// fin de phrase.
const HANG_MS: u32 = 400;
/// Demi-largeur du filtre, en périodes de la fréquence de coupure.
const LOBES: f32 = 12.0;
/// Positions intermédiaires du filtre rangées en table.
const PHASES: usize = 256;

/// Change la fréquence d'un son reçu par morceaux, en retirant ce qui se replierait.
#[derive(Debug)]
struct Resampler {
    /// Échantillons d'entrée par échantillon de sortie.
    step: f64,
    /// Échantillons d'entrée de part et d'autre du point calculé.
    reach: usize,
    /// Filtre : `PHASES + 1` lignes de `2 * reach` coefficients.
    table: Vec<f32>,
    input: Vec<f32>,
    /// Position du prochain échantillon de sortie dans `input`.
    at: f64,
}

impl Resampler {
    fn new(rate: u32) -> Self {
        let step = f64::from(rate) / f64::from(SAMPLE_RATE);
        // Part de la bande d'entrée gardée : sous la moitié de la plus petite fréquence.
        let cutoff = 0.92 * (1.0 / step as f32).min(1.0);
        let reach = (LOBES / cutoff).ceil() as usize;
        let mut table = Vec::with_capacity((PHASES + 1) * 2 * reach);
        for phase in 0..=PHASES {
            let shift = phase as f32 / PHASES as f32;
            let start = table.len();
            for tap in 0..2 * reach {
                let t = tap as f32 - (reach as f32 - 1.0) - shift;
                let x = PI * t * cutoff;
                let sinc = if x.abs() < 1e-6 { 1.0 } else { x.sin() / x };
                let window = 0.5 + 0.5 * (PI * t / reach as f32).clamp(-PI, PI).cos();
                table.push(sinc * window);
            }
            let sum: f32 = table[start..].iter().sum();
            for value in &mut table[start..] {
                *value /= sum;
            }
        }
        Self {
            step,
            reach,
            table,
            input: vec![0.0; reach],
            at: reach as f64,
        }
    }

    fn push(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        self.input.extend_from_slice(samples);
        let taps = 2 * self.reach;
        loop {
            let whole = self.at as usize;
            let first = whole + 1 - self.reach;
            let Some(around) = self.input.get(first..first + taps) else {
                break;
            };
            let phase = ((self.at - whole as f64) * PHASES as f64).round() as usize;
            let row = &self.table[phase * taps..(phase + 1) * taps];
            out.push(around.iter().zip(row).map(|(a, b)| a * b).sum());
            self.at += self.step;
        }
        let used = (self.at as usize + 1 - self.reach).min(self.input.len());
        self.input.drain(..used);
        self.at -= used as f64;
    }
}

/// Voix du joueur, du micro au réseau.
#[derive(Debug)]
pub struct Talker {
    rate: u32,
    resampler: Resampler,
    encoder: VoiceEncoder,
    pending: Vec<f32>,
    seq: u16,
    level: f32,
    /// Trames qui passent encore après le dernier mot (activation vocale).
    hang: u32,
}

impl Talker {
    /// Voix d'un micro à `rate` Hz.
    ///
    /// # Errors
    /// Fréquence hors de [`MIC_RATES`], ou codec refusé.
    pub fn new(rate: u32) -> Result<Self, VoiceError> {
        if !MIC_RATES.contains(&rate) {
            return Err(VoiceError::Config(format!(
                "micro à {rate} Hz non pris en charge ({} à {} Hz)",
                MIC_RATES.start(),
                MIC_RATES.end()
            )));
        }
        Ok(Self {
            rate,
            resampler: Resampler::new(rate),
            encoder: VoiceEncoder::new()?,
            pending: Vec::new(),
            seq: 0,
            level: 0.0,
            hang: 0,
        })
    }

    /// Fréquence du micro (Hz).
    #[must_use]
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Niveau (RMS) de la dernière trame.
    #[must_use]
    pub fn level(&self) -> f32 {
        self.level
    }

    /// L'activation vocale laisse-t-elle passer la voix ?
    #[must_use]
    pub fn speaking(&self) -> bool {
        self.hang > 0
    }

    /// Oublie le son en attente : la prochaine phrase ne commence pas par la fin de la
    /// précédente.
    pub fn pause(&mut self) {
        self.pending.clear();
        self.resampler = Resampler::new(self.rate);
        self.hang = 0;
        self.level = 0.0;
    }

    /// Ajoute du son du micro et rend les trames complètes. `flags` : radio, canal.
    /// `gate` : ne laisse passer que ce qui dépasse [`VOICE_THRESHOLD`].
    ///
    /// # Errors
    /// Encodage impossible.
    pub fn push(
        &mut self,
        samples: &[f32],
        flags: u8,
        gate: bool,
    ) -> Result<Vec<UpFrame>, VoiceError> {
        self.resampler.push(samples, &mut self.pending);
        // Une image très longue (chargement) : le vieux son ne vaut plus rien.
        let most = (SAMPLE_RATE * MAX_QUEUE_MS / 1000) as usize;
        if self.pending.len() > most {
            self.pending.drain(..self.pending.len() - most);
        }
        let mut frames = Vec::new();
        let whole = self.pending.len() / FRAME_SAMPLES * FRAME_SAMPLES;
        for block in self.pending[..whole].as_chunks::<FRAME_SAMPLES>().0 {
            self.level = rms(block);
            if self.level >= VOICE_THRESHOLD {
                self.hang = HANG_MS / FRAME_MS;
            } else {
                self.hang = self.hang.saturating_sub(1);
            }
            if gate && self.hang == 0 {
                continue;
            }
            frames.push(UpFrame {
                seq: self.seq,
                flags,
                audio: self.encoder.encode(block)?,
            });
            self.seq = self.seq.wrapping_add(1);
        }
        self.pending.drain(..whole);
        Ok(frames)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(freq: f32, rate: u32, count: usize) -> Vec<f32> {
        (0..count)
            .map(|i| 0.5 * (2.0 * PI * freq * i as f32 / rate as f32).sin())
            .collect()
    }

    fn resampled(freq: f32, rate: u32) -> Vec<f32> {
        let mut resampler = Resampler::new(rate);
        let mut out = Vec::new();
        for part in wave(freq, rate, rate as usize).chunks(441) {
            resampler.push(part, &mut out);
        }
        out
    }

    #[test]
    fn a_voice_keeps_its_pitch_and_level_from_any_microphone() {
        for rate in [8_000, 16_000, 44_100, 48_000, 96_000] {
            let out = resampled(440.0, rate);
            assert!(
                (out.len() as i32 - 16_000).abs() < 60,
                "{rate} : {}",
                out.len()
            );
            let middle = &out[2_000..14_000];
            let level = rms(middle);
            assert!((level - 0.3535).abs() < 0.01, "{rate} Hz : niveau {level}");
            let rises = middle
                .windows(2)
                .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
                .count();
            assert!(
                (rises as i32 - 330).abs() <= 1,
                "{rate} Hz : {rises} périodes"
            );
        }
    }

    #[test]
    fn what_a_voice_frame_cannot_hold_does_not_fold_back() {
        let level = rms(&resampled(11_000.0, 48_000)[2_000..14_000]);
        assert!(level < 0.003, "repliement : {level}");
    }

    #[test]
    fn the_gate_waits_for_a_voice_and_keeps_the_end_of_the_sentence() {
        let mut talker = Talker::new(48_000).unwrap();
        let quiet = vec![0.0; 960];
        let voice = wave(300.0, 48_000, 960);
        let mut sent = |sound: &[f32], times: usize| -> usize {
            (0..times)
                .map(|_| talker.push(sound, 0, true).unwrap().len())
                .sum()
        };
        assert_eq!(sent(&quiet, 50), 0);
        assert!(sent(&voice, 50) >= 49);
        let tail = sent(&quiet, 100);
        assert!((18..=22).contains(&tail), "{tail}");
    }

    #[test]
    fn a_long_image_does_not_send_old_words() {
        let mut talker = Talker::new(48_000).unwrap();
        let frames = talker.push(&wave(300.0, 48_000, 96_000), 0, false).unwrap();
        assert_eq!(frames.len(), 10);
        assert!(Talker::new(100).is_err());
    }
}
