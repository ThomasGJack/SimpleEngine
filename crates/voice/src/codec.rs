//! Codec IMA ADPCM 4 bits (8 kHz mono → 32 kbit/s) pour les trames de 20 ms.
//!
//! Choix de la phase 36 (voir `docs/decisions.md`) : Opus serait meilleur (≈ 16 kbit/s à
//! qualité égale) mais c'est une bibliothèque C (compilateur C + cmake, liaison par
//! plateforme). L'IMA ADPCM est du Rust pur, déterministe, sans dépendance, et chaque trame
//! est **indépendante** (l'état du prédicteur est dans l'en-tête) : une trame perdue ne
//! corrompt pas les suivantes. Le trait [`VoiceCodec`] permet de brancher Opus plus tard.

use crate::VoiceError;

/// Fréquence d'échantillonnage de la voix (Hz).
pub const SAMPLE_RATE: u32 = 8_000;
/// Durée d'une trame (ms).
pub const FRAME_MS: u32 = 20;
/// Échantillons par trame (160 à 8 kHz).
pub const FRAME_SAMPLES: usize = (SAMPLE_RATE * FRAME_MS / 1000) as usize;
/// Octets d'une trame encodée : 3 octets d'état + 4 bits par échantillon.
pub const ENCODED_FRAME_BYTES: usize = 3 + FRAME_SAMPLES / 2;

const INDEX_TABLE: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];

const STEP_TABLE: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408,
    449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066,
    2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630,
    9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794,
    32767,
];

/// Codec de voix interchangeable (ADPCM aujourd'hui, Opus plus tard).
pub trait VoiceCodec {
    /// Nom court (`"ima-adpcm"`), affiché par l'outil MCP `voice_stats`.
    fn name(&self) -> &'static str;
    /// Encode exactement [`FRAME_SAMPLES`] échantillons (−1.0 à 1.0).
    fn encode(&mut self, samples: &[f32]) -> Vec<u8>;
    /// Décode une trame.
    ///
    /// # Errors
    /// Trame tronquée ou état invalide.
    fn decode(&mut self, bytes: &[u8]) -> Result<Vec<f32>, VoiceError>;
}

/// IMA ADPCM, trames indépendantes.
#[derive(Debug, Clone, Copy, Default)]
pub struct AdpcmCodec;

fn to_i16(sample: f32) -> i32 {
    (sample.clamp(-1.0, 1.0) * 32767.0).round() as i32
}

fn step_once(code: u8, predictor: &mut i32, index: &mut i32) {
    let step = STEP_TABLE[*index as usize];
    let mut diff = step >> 3;
    if code & 4 != 0 {
        diff += step;
    }
    if code & 2 != 0 {
        diff += step >> 1;
    }
    if code & 1 != 0 {
        diff += step >> 2;
    }
    if code & 8 != 0 {
        *predictor -= diff;
    } else {
        *predictor += diff;
    }
    *predictor = (*predictor).clamp(-32768, 32767);
    *index = (*index + INDEX_TABLE[usize::from(code & 15)]).clamp(0, 88);
}

impl AdpcmCodec {
    /// Encode une trame (complétée par du silence si `samples` est plus court).
    #[must_use]
    pub fn encode_frame(samples: &[f32]) -> Vec<u8> {
        let first = samples.first().map_or(0, |s| to_i16(*s));
        let mut predictor = first;
        // Indice de départ adapté à l'amplitude de la trame : convergence immédiate.
        let peak = samples
            .iter()
            .take(8)
            .map(|s| (to_i16(*s) - first).abs())
            .max()
            .unwrap_or(0);
        let mut index = STEP_TABLE
            .iter()
            .position(|s| *s >= peak / 4)
            .unwrap_or(0) as i32;
        let mut out = Vec::with_capacity(ENCODED_FRAME_BYTES);
        out.extend_from_slice(&(predictor as i16).to_le_bytes());
        out.push(index as u8);
        let mut nibble: Option<u8> = None;
        for i in 0..FRAME_SAMPLES {
            let target = samples.get(i).map_or(0, |s| to_i16(*s));
            let step = STEP_TABLE[index as usize];
            let mut diff = target - predictor;
            let mut code = 0u8;
            if diff < 0 {
                code = 8;
                diff = -diff;
            }
            let mut threshold = step;
            for bit in [4u8, 2, 1] {
                if diff >= threshold {
                    code |= bit;
                    diff -= threshold;
                }
                threshold >>= 1;
            }
            step_once(code, &mut predictor, &mut index);
            match nibble.take() {
                None => nibble = Some(code),
                Some(low) => out.push(low | (code << 4)),
            }
        }
        if let Some(low) = nibble {
            out.push(low);
        }
        out
    }

    /// Décode une trame.
    ///
    /// # Errors
    /// [`VoiceError::Truncated`] si la trame fait moins de [`ENCODED_FRAME_BYTES`] octets.
    pub fn decode_frame(bytes: &[u8]) -> Result<Vec<f32>, VoiceError> {
        if bytes.len() < ENCODED_FRAME_BYTES {
            return Err(VoiceError::Truncated {
                what: "trame ADPCM",
                expected: ENCODED_FRAME_BYTES,
                got: bytes.len(),
            });
        }
        let mut predictor = i32::from(i16::from_le_bytes([bytes[0], bytes[1]]));
        let mut index = i32::from(bytes[2]).clamp(0, 88);
        let mut out = Vec::with_capacity(FRAME_SAMPLES);
        for byte in &bytes[3..ENCODED_FRAME_BYTES] {
            for code in [byte & 15, byte >> 4] {
                step_once(code, &mut predictor, &mut index);
                out.push(predictor as f32 / 32768.0);
            }
        }
        out.truncate(FRAME_SAMPLES);
        Ok(out)
    }
}

impl VoiceCodec for AdpcmCodec {
    fn name(&self) -> &'static str {
        "ima-adpcm"
    }

    fn encode(&mut self, samples: &[f32]) -> Vec<u8> {
        Self::encode_frame(samples)
    }

    fn decode(&mut self, bytes: &[u8]) -> Result<Vec<f32>, VoiceError> {
        Self::decode_frame(bytes)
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
    use crate::synth::tone;

    #[test]
    fn roundtrip_keeps_the_signal() {
        let samples = tone(440.0, 0.5, 0, FRAME_SAMPLES);
        let bytes = AdpcmCodec::encode_frame(&samples);
        assert_eq!(bytes.len(), ENCODED_FRAME_BYTES);
        let back = AdpcmCodec::decode_frame(&bytes).unwrap();
        assert_eq!(back.len(), FRAME_SAMPLES);
        let err: Vec<f32> = samples.iter().zip(&back).map(|(a, b)| a - b).collect();
        let snr = 20.0 * (rms(&samples) / rms(&err)).log10();
        assert!(snr > 15.0, "SNR {snr:.1} dB");
        assert!((rms(&back) - rms(&samples)).abs() < 0.03);
    }

    #[test]
    fn silence_stays_silent_and_truncated_is_explained() {
        let back = AdpcmCodec::decode_frame(&AdpcmCodec::encode_frame(&[0.0; 160])).unwrap();
        assert!(rms(&back) < 0.001);
        let err = AdpcmCodec::decode_frame(&[1, 2, 3]).unwrap_err().to_string();
        assert!(err.contains("83") && err.contains('3'), "{err}");
    }
}
