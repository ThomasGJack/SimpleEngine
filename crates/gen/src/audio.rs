//! Sons, musique et voix générés en WAV (PCM 16 bits mono, 44,1 kHz), lisibles par `kira`.

use serde::{Deserialize, Serialize};

use crate::GenError;
use crate::rng::Rng;

/// Fréquence d'échantillonnage.
pub const SAMPLE_RATE: u32 = 44_100;

/// Encode des échantillons [-1, 1] en WAV.
#[must_use]
pub fn encode_wav(samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32_000.0) as i16).to_le_bytes());
    }
    out
}

/// Sortes de bruitages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundKind {
    /// Pas sur la terre.
    Pas,
    /// Coup sourd.
    Coup,
    /// Objet ramassé.
    Ramasser,
    /// Pièce de monnaie.
    Piece,
    /// Porte qui grince.
    Porte,
    /// Éclaboussure.
    Eau,
    /// Clic d'interface.
    Clic,
}

impl SoundKind {
    /// Toutes les sortes.
    pub const ALL: [Self; 7] = [
        Self::Pas,
        Self::Coup,
        Self::Ramasser,
        Self::Piece,
        Self::Porte,
        Self::Eau,
        Self::Clic,
    ];

    /// Nom.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pas => "pas",
            Self::Coup => "coup",
            Self::Ramasser => "ramasser",
            Self::Piece => "piece",
            Self::Porte => "porte",
            Self::Eau => "eau",
            Self::Clic => "clic",
        }
    }

    /// Depuis un nom ou une description.
    ///
    /// # Errors
    /// Message listant les sortes.
    pub fn parse(text: &str) -> Result<Self, String> {
        let t = text.to_lowercase();
        Self::ALL
            .into_iter()
            .find(|k| t.contains(k.as_str()))
            .or_else(|| {
                [
                    ("step", Self::Pas),
                    ("hit", Self::Coup),
                    ("pickup", Self::Ramasser),
                    ("coin", Self::Piece),
                    ("pièce", Self::Piece),
                    ("door", Self::Porte),
                    ("splash", Self::Eau),
                    ("click", Self::Clic),
                ]
                .into_iter()
                .find(|(w, _)| t.contains(w))
                .map(|(_, k)| k)
            })
            .ok_or_else(|| {
                format!(
                    "son « {text} » inconnu ; sortes : {}",
                    Self::ALL.map(Self::as_str).join(", ")
                )
            })
    }
}

fn env(t: f32, attack: f32, decay: f32) -> f32 {
    if t < attack {
        t / attack
    } else {
        (-(t - attack) / decay).exp()
    }
}

/// Synthèse d'un échantillon à l'instant `t` (s).
type Synth = Box<dyn FnMut(f32, &mut Rng) -> f32>;

/// Bruitage `kind` (variante `seed`), en WAV.
#[must_use]
pub fn generate_sound(kind: SoundKind, seed: u64) -> Vec<u8> {
    let mut rng = Rng::new(seed);
    let pitch = rng.range(0.9, 1.1);
    let (dur, f): (f32, Synth) = match kind {
        SoundKind::Pas => (
            0.18,
            Box::new(move |t, r| (r.unit() * 2.0 - 1.0) * env(t, 0.005, 0.04) * 0.7),
        ),
        SoundKind::Coup => (
            0.3,
            Box::new(move |t, r| {
                ((t * 90.0 * pitch * std::f32::consts::TAU).sin() * 0.8 + (r.unit() - 0.5) * 0.4)
                    * env(t, 0.002, 0.07)
            }),
        ),
        SoundKind::Ramasser => (
            0.25,
            Box::new(move |t, _| {
                (t * (600.0 + 1200.0 * t) * pitch * std::f32::consts::TAU).sin()
                    * env(t, 0.01, 0.1)
                    * 0.6
            }),
        ),
        SoundKind::Piece => (
            0.4,
            Box::new(move |t, _| {
                let f = if t < 0.08 { 988.0 } else { 1319.0 } * pitch;
                (t * f * std::f32::consts::TAU).sin().signum() * 0.25 * env(t, 0.003, 0.15)
            }),
        ),
        SoundKind::Porte => (
            0.9,
            Box::new(move |t, r| {
                ((t * (180.0 + 60.0 * (t * 7.0).sin()) * pitch * std::f32::consts::TAU).sin() * 0.4
                    + (r.unit() - 0.5) * 0.1)
                    * env(t, 0.05, 0.5)
            }),
        ),
        SoundKind::Eau => (
            0.6,
            Box::new(move |t, r| {
                ((r.unit() - 0.5) * 0.6
                    + (t * 400.0 * (1.0 - t) * std::f32::consts::TAU).sin() * 0.2)
                    * env(t, 0.01, 0.2)
            }),
        ),
        SoundKind::Clic => (
            0.05,
            Box::new(move |t, _| {
                (t * 2000.0 * pitch * std::f32::consts::TAU).sin() * env(t, 0.001, 0.01)
            }),
        ),
    };
    let mut f = f;
    let n = (dur * SAMPLE_RATE as f32) as usize;
    let samples: Vec<f32> = (0..n)
        .map(|i| f(i as f32 / SAMPLE_RATE as f32, &mut rng))
        .collect();
    encode_wav(&samples)
}

/// Humeur d'une musique.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mood {
    /// Village paisible (majeur, lent).
    Paisible,
    /// Aventure (majeur, rapide).
    Aventure,
    /// Mystère (mineur, lent).
    Mystere,
    /// Combat (mineur, rapide).
    Combat,
}

impl Mood {
    /// Depuis une description (« calme », « combat »…).
    #[must_use]
    pub fn from_text(text: &str) -> Self {
        let t = text.to_lowercase();
        if ["combat", "bataille", "boss", "fight"]
            .iter()
            .any(|w| t.contains(w))
        {
            Self::Combat
        } else if ["myst", "nuit", "grotte", "sombre", "dark"]
            .iter()
            .any(|w| t.contains(w))
        {
            Self::Mystere
        } else if ["aventure", "voyage", "explor", "adventure"]
            .iter()
            .any(|w| t.contains(w))
        {
            Self::Aventure
        } else {
            Self::Paisible
        }
    }

    fn tempo_and_scale(self) -> (f32, [i32; 7]) {
        const MAJOR: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
        const MINOR: [i32; 7] = [0, 2, 3, 5, 7, 8, 10];
        match self {
            Self::Paisible => (84.0, MAJOR),
            Self::Aventure => (126.0, MAJOR),
            Self::Mystere => (72.0, MINOR),
            Self::Combat => (148.0, MINOR),
        }
    }
}

/// Musique en boucle : `bars` mesures à 4 temps (mélodie, basse, accords), en WAV.
#[must_use]
pub fn generate_music(mood: Mood, bars: u32, seed: u64) -> Vec<u8> {
    let (bpm, scale) = mood.tempo_and_scale();
    let mut rng = Rng::new(seed);
    let beat = 60.0 / bpm;
    let bars = bars.clamp(1, 64);
    let progression = [0usize, 5, 3, 4];
    let root = 57.0; // la3
    let freq = |degree: i32| {
        let octave = degree.div_euclid(7);
        let semis = scale[degree.rem_euclid(7) as usize] + 12 * octave;
        440.0 * 2f32.powf((root + semis as f32 - 69.0) / 12.0)
    };
    let total = (bars as f32 * 4.0 * beat * SAMPLE_RATE as f32) as usize;
    let mut out = vec![0.0f32; total];
    let mut add = |start: f32, len: f32, f: f32, vol: f32, square: bool| {
        let s0 = (start * SAMPLE_RATE as f32) as usize;
        let n = (len * SAMPLE_RATE as f32) as usize;
        for i in 0..n {
            let Some(slot) = out.get_mut(s0 + i) else {
                break;
            };
            let t = i as f32 / SAMPLE_RATE as f32;
            let w = (t * f * std::f32::consts::TAU).sin();
            let w = if square { w.signum() * 0.5 } else { w };
            *slot += w * vol * env(t, 0.01, len * 0.6);
        }
    };
    let mut melody = 7;
    for bar in 0..bars {
        let chord = progression[bar as usize % 4] as i32;
        let t0 = bar as f32 * 4.0 * beat;
        add(t0, 4.0 * beat, freq(chord - 7), 0.22, false);
        for k in [0, 2, 4] {
            add(t0, 4.0 * beat, freq(chord + k), 0.07, false);
        }
        for step in 0..8 {
            if rng.unit() < 0.2 {
                continue;
            }
            melody = (melody + [-2, -1, 1, 2, 0][rng.below(5)]).clamp(4, 14);
            let target = if step % 4 == 0 {
                chord + 7 + [0, 2, 4][rng.below(3)]
            } else {
                melody
            };
            add(
                t0 + step as f32 * beat / 2.0,
                beat / 2.0,
                freq(target),
                0.12,
                mood == Mood::Combat,
            );
        }
    }
    let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs())).max(1e-3);
    for s in &mut out {
        *s *= 0.8 / peak;
    }
    encode_wav(&out)
}

/// Voix « babillage » : une syllabe chantée par syllabe du texte, hauteur tirée de la voix
/// (style des jeux de vie), sans fournisseur externe.
#[must_use]
pub fn generate_babble(text: &str, voice_pitch: f32, seed: u64) -> Vec<u8> {
    let mut rng = Rng::new(seed ^ Rng::seed_from(text));
    let syllables = text
        .split_whitespace()
        .map(|w| {
            w.chars()
                .filter(|c| "aeiouyàâéèêëîïôöùûü".contains(c.to_ascii_lowercase()))
                .count()
                .max(1)
        })
        .sum::<usize>()
        .clamp(1, 200);
    let syl = 0.11;
    let mut out = Vec::new();
    for _ in 0..syllables {
        let f = voice_pitch * rng.range(0.85, 1.2);
        let formant = rng.range(2.0, 3.5);
        let n = (syl * SAMPLE_RATE as f32) as usize;
        for i in 0..n {
            let t = i as f32 / SAMPLE_RATE as f32;
            let w = (t * f * std::f32::consts::TAU).sin() * 0.6
                + (t * f * formant * std::f32::consts::TAU).sin() * 0.25;
            out.push(w * env(t, 0.01, 0.05) * 0.8);
        }
        out.extend(std::iter::repeat_n(
            0.0,
            (0.02 * SAMPLE_RATE as f32) as usize,
        ));
    }
    encode_wav(&out)
}

/// Vérifie qu'un WAV produit est bien formé (en-tête, taille).
///
/// # Errors
/// Message lisible.
pub fn check_wav(bytes: &[u8]) -> Result<f32, GenError> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(GenError::Request("WAV invalide".to_owned()));
    }
    let data = u32::from_le_bytes([bytes[40], bytes[41], bytes[42], bytes[43]]);
    Ok(data as f32 / 2.0 / SAMPLE_RATE as f32)
}
