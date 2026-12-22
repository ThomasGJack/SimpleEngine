//! Codec Opus de la voix (16 kHz mono, trames de 20 ms), en Rust par `ruopus`.
//!
//! Le mode parole d'Opus (SILK) à [`BITRATE`] consomme la moitié de l'ancien ADPCM. Sur huit
//! enregistrements de vraies voix, il fait mieux partout : PESQ de 3,91 contre 3,51 en bande
//! téléphonique et 3,58 contre 2,66 en bande large (4,5 au plus). Mesures et choix de la bande
//! dans `docs/decisions.md`.
//!
//! Une trame dépend des précédentes : un encodeur par micro et un décodeur par orateur.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};

use ruopus::{Application, Bandwidth, OpusDecoder, OpusEncoder};

use crate::VoiceError;

/// Fréquence d'échantillonnage de la voix (Hz).
pub const SAMPLE_RATE: u32 = 16_000;
/// Durée d'une trame (ms).
pub const FRAME_MS: u32 = 20;
/// Échantillons par trame (320 à 16 kHz).
pub const FRAME_SAMPLES: usize = (SAMPLE_RATE * FRAME_MS / 1000) as usize;
/// Débit visé (bit/s).
pub const BITRATE: u32 = 16_000;
/// Octets d'audio au plus dans une trame ; une trame ordinaire en fait une quarantaine.
pub const MAX_AUDIO_BYTES: usize = 120;

/// Encodeur d'un micro.
pub struct VoiceEncoder(OpusEncoder);

impl fmt::Debug for VoiceEncoder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("VoiceEncoder")
    }
}

impl VoiceEncoder {
    /// Encodeur au débit [`BITRATE`].
    ///
    /// # Errors
    /// Réglage refusé par le codec.
    pub fn new() -> Result<Self, VoiceError> {
        let mut encoder = OpusEncoder::try_with_rate(SAMPLE_RATE, 1)
            .map_err(|e| VoiceError::Codec(e.to_string()))?;
        encoder.set_application(Application::Voip);
        encoder.set_bitrate(Some(BITRATE));
        // À ce débit, 6 kHz de bande sonne mieux que 8 : moins de détails, mais justes.
        encoder.set_bandwidth(Bandwidth::MediumBand);
        Ok(Self(encoder))
    }

    /// Encode une trame de [`FRAME_SAMPLES`] échantillons (−1 à 1) ; plus courte, elle est
    /// complétée par du silence.
    ///
    /// # Errors
    /// Trame trop longue.
    pub fn encode(&mut self, samples: &[f32]) -> Result<Vec<u8>, VoiceError> {
        if samples.len() > FRAME_SAMPLES {
            return Err(VoiceError::TooLong {
                what: "trame de voix (échantillons)",
                limit: FRAME_SAMPLES,
                got: samples.len(),
            });
        }
        let mut frame = [0.0; FRAME_SAMPLES];
        for (out, s) in frame.iter_mut().zip(samples) {
            *out = if s.is_finite() {
                s.clamp(-1.0, 1.0)
            } else {
                0.0
            };
        }
        self.0
            .encode_silk(&frame, MAX_AUDIO_BYTES)
            .map_err(|e| VoiceError::Codec(e.to_string()))
    }
}

/// Décodeur d'un orateur.
pub struct VoiceDecoder(OpusDecoder);

impl fmt::Debug for VoiceDecoder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("VoiceDecoder")
    }
}

impl VoiceDecoder {
    /// Décodeur neuf.
    ///
    /// # Errors
    /// Réglage refusé par le codec.
    pub fn new() -> Result<Self, VoiceError> {
        OpusDecoder::try_with_rate(SAMPLE_RATE, 1)
            .map(Self)
            .map_err(|e| VoiceError::Codec(e.to_string()))
    }

    /// Décode une trame en [`FRAME_SAMPLES`] échantillons.
    ///
    /// # Errors
    /// Trame illisible, ou d'une autre durée que 20 ms.
    pub fn decode(&mut self, bytes: &[u8]) -> Result<Vec<f32>, VoiceError> {
        self.guarded(|d| d.decode_packet(bytes).map_err(|e| e.to_string()))
    }

    /// Invente une trame perdue : la voix se prolonge en s'éteignant.
    ///
    /// # Errors
    /// Décodeur en panne.
    pub fn conceal(&mut self) -> Result<Vec<f32>, VoiceError> {
        self.guarded(|d| d.try_decode_lost(FRAME_SAMPLES).map_err(|e| e.to_string()))
    }

    /// Ces octets viennent d'un autre joueur : même un défaut du codec ne doit pas arrêter le
    /// jeu.
    fn guarded(
        &mut self,
        run: impl FnOnce(&mut OpusDecoder) -> Result<Vec<f32>, String>,
    ) -> Result<Vec<f32>, VoiceError> {
        let decoder = &mut self.0;
        let samples = match catch_unwind(AssertUnwindSafe(|| run(decoder))) {
            Ok(result) => result.map_err(VoiceError::Codec)?,
            Err(_) => {
                *self = Self::new()?;
                return Err(VoiceError::Codec("trame refusée par le décodeur".into()));
            }
        };
        if samples.len() != FRAME_SAMPLES {
            return Err(VoiceError::Codec(format!(
                "trame de {} échantillons, {FRAME_SAMPLES} attendus",
                samples.len()
            )));
        }
        Ok(samples
            .into_iter()
            .map(|s| {
                if s.is_finite() {
                    s.clamp(-1.0, 1.0)
                } else {
                    0.0
                }
            })
            .collect())
    }
}

/// Niveau efficace (RMS) d'un signal.
#[must_use]
pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples.iter().map(|s| f64::from(*s) * f64::from(*s)).sum();
    (sum / samples.len() as f64).sqrt() as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::tone_frame;

    #[test]
    fn a_tone_comes_back_at_the_same_level_and_silence_stays_silent() {
        let (mut enc, mut dec) = (VoiceEncoder::new().unwrap(), VoiceDecoder::new().unwrap());
        let mut heard = Vec::new();
        for seq in 0..25 {
            let bytes = enc.encode(&tone_frame(440.0, 0.4, seq)).unwrap();
            assert!(!bytes.is_empty() && bytes.len() <= MAX_AUDIO_BYTES);
            heard.extend(dec.decode(&bytes).unwrap());
        }
        let level = rms(&heard[10 * FRAME_SAMPLES..]);
        assert!(
            (level / (0.4 / 2.0_f32.sqrt()) - 1.0).abs() < 0.1,
            "{level}"
        );
        let (mut enc, mut dec) = (VoiceEncoder::new().unwrap(), VoiceDecoder::new().unwrap());
        for _ in 0..10 {
            let back = dec.decode(&enc.encode(&[]).unwrap()).unwrap();
            assert!(rms(&back) < 1e-3);
        }
    }

    /// Paquets d'un joueur malveillant : octets au hasard, ou vraie trame abîmée.
    #[test]
    fn hostile_packets_never_stop_the_game() {
        let mut enc = VoiceEncoder::new().unwrap();
        let mut dec = VoiceDecoder::new().unwrap();
        let mut seed = 1_u32;
        let mut dice = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        for n in 0..6_000_u64 {
            let mut bytes = if n % 2 == 0 {
                enc.encode(&tone_frame(200.0 + (n % 700) as f32, 0.5, n))
                    .unwrap()
            } else {
                (0..dice() as usize % MAX_AUDIO_BYTES)
                    .map(|_| dice() as u8)
                    .collect()
            };
            for _ in 0..dice() % 4 {
                if !bytes.is_empty() {
                    let i = dice() as usize % bytes.len();
                    bytes[i] = dice() as u8;
                }
            }
            if let Ok(samples) = dec.decode(&bytes) {
                assert_eq!(samples.len(), FRAME_SAMPLES);
                assert!(samples.iter().all(|s| s.abs() <= 1.0));
            }
        }
    }
}
