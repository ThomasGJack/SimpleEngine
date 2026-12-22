//! Comparaison mesurée d'Opus et de l'ancien codec : débit, et écart entendu.
//!
//! L'écart est la « distorsion spectrale de Bark » (Wang, Sekey et Gersho, 1992) : le son est
//! découpé comme le fait l'oreille, en bandes de Bark, puis ramené à la force ressentie
//! (puissance 0,23, loi de Zwicker). 0 = identique.

use std::f32::consts::{PI, TAU};

use serde::Serialize;

use crate::VoiceError;
use crate::adpcm::AdpcmCodec;
use crate::codec::{FRAME_MS, FRAME_SAMPLES, SAMPLE_RATE, VoiceDecoder, VoiceEncoder, rms};

/// Mesures d'un codec.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CodecScore {
    /// Nom.
    pub codec: &'static str,
    /// Débit moyen (kbit/s).
    pub kbps: f32,
    /// Écart entendu sur toute la bande (0 à 8 kHz) ; 0 = identique.
    pub distortion: f32,
    /// Écart entendu dans la bande du téléphone (0 à 4 kHz), la seule de l'ancien codec.
    pub distortion_phone: f32,
}

/// Résultat de la comparaison.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CodecCheck {
    /// Durée de voix utilisée (s).
    pub seconds: f32,
    /// Opus, puis l'ancien codec.
    pub scores: [CodecScore; 2],
    /// Écart d'Opus quand une trame sur dix se perd.
    pub distortion_with_losses: f32,
    /// Opus consomme moins, à qualité au moins égale.
    pub ok: bool,
}

/// Voix synthétique de `seconds` secondes : cordes vocales, voyelles, consonnes soufflées et
/// silences. Toujours la même, pour un essai qui se refait à l'identique.
#[must_use]
pub fn speech(seconds: f32) -> Vec<f32> {
    // Formants (Hz) des voyelles a, i, ou, é, o (moyennes de Peterson et Barney).
    const VOWELS: [[f32; 4]; 5] = [
        [730.0, 1090.0, 2440.0, 3500.0],
        [270.0, 2290.0, 3010.0, 3700.0],
        [300.0, 870.0, 2240.0, 3400.0],
        [530.0, 1840.0, 2480.0, 3600.0],
        [570.0, 840.0, 2410.0, 3400.0],
    ];
    let rate = SAMPLE_RATE as f32;
    let count = (seconds * rate) as usize;
    let mut out = Vec::with_capacity(count);
    let mut poles = [[0.0_f32; 2]; 4];
    let (mut phase, mut seed, mut hiss) = (0.0_f32, 1_u32, 0.0_f32);
    for i in 0..count {
        let t = i as f32 / rate;
        // Une syllabe de 220 ms : consonne soufflée, voyelle, puis chute ; une pause sur cinq.
        let syllable = (t / 0.22) as usize;
        let x = t / 0.22 - syllable as f32;
        let pause = syllable % 5 == 4;
        let voiced = if pause {
            0.0
        } else {
            ((x - 0.25) / 0.1).clamp(0.0, 1.0) * ((1.0 - x) / 0.2).clamp(0.0, 1.0)
        };
        let breath = if pause || x > 0.3 {
            0.0
        } else {
            (PI * x / 0.3).sin()
        };
        let pitch = 120.0 + 35.0 * (TAU * 0.4 * t).sin() + 10.0 * (TAU * 1.7 * t).sin();
        phase = (phase + pitch / rate).fract();
        // Ouverture des cordes vocales (Rosenberg), dérivée par la bouche.
        let flow = if phase < 0.4 {
            (PI * phase / 0.4).sin()
        } else if phase < 0.56 {
            -2.5 * (PI * (phase - 0.4) / 0.16).sin()
        } else {
            0.0
        };
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let noise = seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
        let hissing = noise - hiss;
        hiss = noise;
        let mut throat = flow * voiced + 0.01 * noise * voiced;
        for (f, y) in VOWELS[syllable % 5].iter().zip(&mut poles) {
            let r = (-PI * (60.0 + 0.03 * f) / rate).exp();
            let (k1, k2) = (2.0 * r * (TAU * f / rate).cos(), r * r);
            let next = throat * (1.0 - k1 + k2) + k1 * y[0] - k2 * y[1];
            *y = [next, y[0]];
            throat = next;
        }
        out.push(throat + 0.06 * hissing * breath);
    }
    let peak = out.iter().fold(1e-9_f32, |m, s| m.max(s.abs()));
    out.iter_mut().for_each(|s| *s *= 0.6 / peak);
    out
}

/// Filtre de demi-bande : prépare un passage de 16 à 8 kHz, ou l'inverse.
fn half_band(samples: &[f32]) -> Vec<f32> {
    const REACH: isize = 32;
    let taps: Vec<f32> = (-REACH..=REACH)
        .map(|k| {
            let x = k as f32;
            let sinc = if k == 0 {
                0.5
            } else {
                (PI * x / 2.0).sin() / (PI * x)
            };
            sinc * (0.5 + 0.5 * (PI * x / (REACH + 1) as f32).cos())
        })
        .collect();
    (0..samples.len() as isize)
        .map(|i| {
            taps.iter()
                .zip(-REACH..=REACH)
                .filter_map(|(t, k)| Some(t * samples.get(usize::try_from(i + k).ok()?)?))
                .sum()
        })
        .collect()
}

fn adpcm(voice: &[f32]) -> Result<(Vec<f32>, usize), VoiceError> {
    let low: Vec<f32> = half_band(voice).into_iter().step_by(2).collect();
    let (mut back, mut bytes) = (Vec::with_capacity(voice.len()), 0);
    for frame in low.as_chunks::<{ FRAME_SAMPLES / 2 }>().0 {
        let packet = AdpcmCodec::encode_frame(frame);
        bytes += packet.len();
        for s in AdpcmCodec::decode_frame(&packet)? {
            back.extend([2.0 * s, 0.0]);
        }
    }
    Ok((half_band(&back), bytes))
}

fn opus(voice: &[f32], lose: usize) -> Result<(Vec<f32>, usize), VoiceError> {
    let (mut encoder, mut decoder) = (VoiceEncoder::new()?, VoiceDecoder::new()?);
    let (mut back, mut bytes) = (Vec::with_capacity(voice.len()), 0);
    for (i, frame) in voice.as_chunks::<FRAME_SAMPLES>().0.iter().enumerate() {
        let packet = encoder.encode(frame)?;
        bytes += packet.len();
        back.extend(if lose > 0 && i % lose == lose - 1 {
            decoder.conceal()?
        } else {
            decoder.decode(&packet)?
        });
    }
    Ok((back, bytes))
}

/// Transformée de Fourier (Cooley-Tukey) ; la longueur est une puissance de 2.
fn fourier(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut size = 2;
    while size <= n {
        for start in (0..n).step_by(size) {
            for k in 0..size / 2 {
                let (s, c) = (-TAU * k as f32 / size as f32).sin_cos();
                let (a, b) = (start + k, start + k + size / 2);
                let (x, y) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                (re[a], im[a]) = (re[a] + x, im[a] + y);
            }
        }
        size *= 2;
    }
}

const WINDOW: usize = 512;

/// Force ressentie dans chaque bande de Bark sous `top` Hz.
fn loudness(window: &[f32], top: f32) -> Vec<f32> {
    let mut re: Vec<f32> = window
        .iter()
        .enumerate()
        .map(|(i, s)| s * (0.5 - 0.5 * (TAU * i as f32 / WINDOW as f32).cos()))
        .collect();
    let mut im = vec![0.0; WINDOW];
    fourier(&mut re, &mut im);
    let mut bands = [0.0_f32; 24];
    for i in 1..WINDOW / 2 {
        let hz = i as f32 * SAMPLE_RATE as f32 / WINDOW as f32;
        if hz < top {
            // Échelle de Bark (Traunmüller, 1990).
            let bark = (26.81 * hz / (1960.0 + hz) - 0.53).max(0.0) as usize;
            bands[bark.min(23)] += re[i] * re[i] + im[i] * im[i];
        }
    }
    // Bruit de fond de l'écoute : 60 dB sous une voix normale.
    bands.iter().map(|e| (e + 1e-3).powf(0.23)).collect()
}

/// Écart entendu entre une voix et sa copie, une fois celle-ci recalée.
fn distortion(voice: &[f32], copy: &[f32], top: f32) -> f32 {
    // Les codecs retardent le son de quelques millisecondes.
    let probe = &voice[..voice.len().min(SAMPLE_RATE as usize)];
    let delay = (0..400)
        .max_by(|a, b| {
            let match_at = |d: usize| -> f32 {
                probe
                    .iter()
                    .zip(copy.iter().skip(d))
                    .map(|(x, y)| x * y)
                    .sum()
            };
            match_at(*a).total_cmp(&match_at(*b))
        })
        .unwrap_or(0);
    let copy = &copy[delay.min(copy.len())..];
    let gain = rms(voice) / rms(copy).max(1e-9);
    let loud = 0.05 * rms(voice);
    let (mut sum, mut count) = (0.0, 0);
    for (a, b) in voice
        .windows(WINDOW)
        .step_by(WINDOW / 2)
        .zip(copy.windows(WINDOW).step_by(WINDOW / 2))
    {
        if rms(a) < loud {
            continue;
        }
        let scaled: Vec<f32> = b.iter().map(|s| s * gain).collect();
        let (x, y) = (loudness(a, top), loudness(&scaled, top));
        let gap: f32 = x.iter().zip(&y).map(|(x, y)| (x - y) * (x - y)).sum();
        let whole: f32 = x.iter().map(|x| x * x).sum();
        sum += gap / whole;
        count += 1;
    }
    sum / count.max(1) as f32
}

/// Fait passer la même voix par les deux codecs.
///
/// # Errors
/// Codec en panne.
pub fn check_codecs() -> Result<CodecCheck, VoiceError> {
    let seconds = 6.0;
    let voice = speech(seconds);
    let score = |codec, (back, bytes): (Vec<f32>, usize)| CodecScore {
        codec,
        kbps: bytes as f32 * 8.0 / (voice.len() / FRAME_SAMPLES) as f32 / FRAME_MS as f32,
        distortion: distortion(&voice, &back, 8000.0),
        distortion_phone: distortion(&voice, &back, 4000.0),
    };
    let new = score("opus", opus(&voice, 0)?);
    let old = score("ima-adpcm", adpcm(&voice)?);
    let distortion_with_losses = distortion(&voice, &opus(&voice, 10)?.0, 8000.0);
    let ok = new.kbps < old.kbps
        && new.distortion <= old.distortion
        && new.distortion_phone <= old.distortion_phone;
    Ok(CodecCheck {
        seconds,
        scores: [new, old],
        distortion_with_losses,
        ok,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opus_costs_less_and_sounds_at_least_as_good() {
        let check = check_codecs().unwrap();
        println!("{check:#?}");
        assert!(check.ok, "{check:?}");
        assert!(check.scores[0].kbps < 0.6 * check.scores[1].kbps);
        assert!(check.distortion_with_losses < 0.2, "{check:?}");
    }

    #[test]
    fn the_measure_itself_is_sound() {
        let voice = speech(2.0);
        assert!(distortion(&voice, &voice, 8000.0) < 1e-6);
        let noisy = |level: f32| -> Vec<f32> {
            voice
                .iter()
                .enumerate()
                .map(|(i, s)| s + level * ((i * 7919 % 101) as f32 / 50.0 - 1.0))
                .collect()
        };
        let (little, much) = (
            distortion(&voice, &noisy(0.005), 8000.0),
            distortion(&voice, &noisy(0.05), 8000.0),
        );
        assert!(little < much, "{little} {much}");
    }
}
