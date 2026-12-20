//! Lip sync : visèmes depuis un texte français (règles graphème → phonème simplifiées) ou
//! depuis l'enveloppe d'amplitude d'un son. Le composant [`LipSync`] vit dans l'ECS ; son
//! temps avance à pas fixe ; le client en tire les poids des blend shapes de la bouche.

use bevy_ecs::component::Component;
use bevy_ecs::system::{Query, Res};
use se_core::FixedStep;
use serde::{Deserialize, Serialize};

use crate::MOUTH_MORPHS;

/// Forme de bouche.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Viseme {
    /// Bouche au repos (silence).
    Repos,
    /// « a », « an » : grande ouverture.
    A,
    /// « é », « è », « ai », « in » : ouverte et étirée.
    E,
    /// « i », « y » : étirée.
    I,
    /// « o », « au », « on » : arrondie ouverte.
    O,
    /// « ou », « u » : arrondie fermée.
    U,
    /// « m », « b », « p » : lèvres fermées.
    M,
    /// « f », « v » : dents sur la lèvre.
    F,
    /// Consonnes de la langue (« l », « t », « d », « n », « s »…) : légère ouverture.
    L,
    /// « ch », « j » : lèvres avancées.
    Ch,
}

impl Viseme {
    /// Poids des blend shapes de la bouche, dans l'ordre de [`MOUTH_MORPHS`].
    #[must_use]
    pub fn weights(self) -> [f32; 5] {
        match self {
            Self::Repos => [0.0; 5],
            Self::A => [0.9, 0.0, 0.1, 0.0, 0.0],
            Self::E => [0.4, 0.0, 0.6, 0.0, 0.0],
            Self::I => [0.15, 0.0, 1.0, 0.0, 0.0],
            Self::O => [0.6, 0.8, 0.0, 0.0, 0.0],
            Self::U => [0.1, 1.0, 0.0, 0.0, 0.0],
            Self::M => [0.0, 0.0, 0.0, 1.0, 0.0],
            Self::F => [0.05, 0.0, 0.0, 0.0, 1.0],
            Self::L => [0.25, 0.0, 0.1, 0.0, 0.0],
            Self::Ch => [0.2, 0.5, 0.0, 0.0, 0.3],
        }
    }

    fn duration(self) -> f32 {
        match self {
            Self::A | Self::E | Self::I | Self::O | Self::U => 0.11,
            Self::Repos => 0.06,
            _ => 0.07,
        }
    }
}

/// Visème centré sur l'instant `t` (secondes depuis le début).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VisemeKey {
    /// Instant (s).
    pub t: f32,
    /// Forme de bouche.
    pub v: Viseme,
}

fn fold_accent(c: char) -> char {
    match c {
        'à' | 'â' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'é',
        'î' | 'ï' => 'i',
        'ô' | 'ö' => 'o',
        'ù' | 'û' | 'ü' => 'u',
        'ç' => 's',
        'œ' => 'e',
        other => other,
    }
}

fn is_vowel(c: char) -> bool {
    matches!(c, 'a' | 'e' | 'é' | 'i' | 'o' | 'u' | 'y')
}

/// Visèmes d'un texte français (sans durée), règles simplifiées : digrammes (« ou », « au »,
/// « eau », « on », « an », « in », « oi », « ch »…), « e » muet en fin de mot, « h » muet,
/// pauses sur les espaces et la ponctuation.
#[must_use]
pub fn phonemes_fr(text: &str) -> Vec<(Viseme, f32)> {
    let chars: Vec<char> = text.to_lowercase().chars().map(fold_accent).collect();
    let mut out: Vec<(Viseme, f32)> = Vec::new();
    let at = |i: usize| chars.get(i).copied().unwrap_or(' ');
    let mut i = 0;
    while i < chars.len() {
        let (c, n1, n2) = (at(i), at(i + 1), at(i + 2));
        let nasal_end = !is_vowel(n2) && n2 != n1; // « an » suivi d'une consonne / fin
        let (v, len) = match (c, n1, n2) {
            ('e', 'a', 'u') => (Some(Viseme::O), 3),
            ('a', 'u', _) => (Some(Viseme::O), 2),
            ('o', 'u', _) => (Some(Viseme::U), 2),
            ('o', 'i', _) => {
                out.push((Viseme::U, Viseme::U.duration() * 0.6));
                (Some(Viseme::A), 2)
            }
            ('a' | 'e', 'i', _) => (Some(Viseme::E), 2),
            ('a' | 'e', 'n' | 'm', _) if nasal_end => (Some(Viseme::A), 2),
            ('o', 'n' | 'm', _) if nasal_end => (Some(Viseme::O), 2),
            ('i' | 'u', 'n' | 'm', _) if nasal_end => (Some(Viseme::E), 2),
            ('c', 'h', _) => (Some(Viseme::Ch), 2),
            ('p', 'h', _) => (Some(Viseme::F), 2),
            ('g', 'e' | 'i' | 'é', _) | ('j', _, _) => (Some(Viseme::Ch), 1),
            ('q', 'u', _) => (Some(Viseme::L), 2),
            ('e', _, _) if !n1.is_alphabetic() && i > 0 && at(i - 1).is_alphabetic() => (None, 1),
            ('a', _, _) => (Some(Viseme::A), 1),
            ('e', _, _) => (Some(Viseme::E), 1),
            ('é', _, _) => (Some(Viseme::E), 1),
            ('i' | 'y', _, _) => (Some(Viseme::I), 1),
            ('o', _, _) => (Some(Viseme::O), 1),
            ('u', _, _) => (Some(Viseme::U), 1),
            ('m' | 'b' | 'p', _, _) => (Some(Viseme::M), 1),
            ('f' | 'v', _, _) => (Some(Viseme::F), 1),
            ('h', _, _) => (None, 1),
            (c, _, _) if c.is_alphabetic() => (Some(Viseme::L), 1),
            ('.' | '!' | '?' | ';' | ':', _, _) => {
                out.push((Viseme::Repos, 0.3));
                (None, 1)
            }
            (',', _, _) => {
                out.push((Viseme::Repos, 0.18));
                (None, 1)
            }
            (c, _, _) if c.is_whitespace() => {
                if out.last().is_some_and(|(v, _)| *v != Viseme::Repos) {
                    out.push((Viseme::Repos, 0.05));
                }
                (None, 1)
            }
            _ => (None, 1),
        };
        if let Some(v) = v {
            // Deux consonnes identiques (« ll », « mm ») : un seul visème.
            if !(len == 1 && c == at(i.wrapping_sub(1)) && i > 0 && !is_vowel(c)) {
                out.push((v, v.duration()));
            }
        }
        i += len;
    }
    out
}

/// Lip sync en cours sur un personnage (composant ECS « LipSync »).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LipSync {
    /// Texte prononcé (information).
    #[serde(default)]
    pub text: String,
    /// Visèmes (depuis un texte).
    #[serde(default)]
    pub keys: Vec<VisemeKey>,
    /// Enveloppe d'amplitude 0..1 (depuis un son), échantillonnée à `rate` Hz.
    #[serde(default)]
    pub amplitude: Vec<f32>,
    /// Fréquence de l'enveloppe (Hz).
    #[serde(default)]
    pub rate: f32,
    /// Temps écoulé (s), avancé à pas fixe.
    #[serde(default)]
    pub time: f32,
}

impl LipSync {
    /// Lip sync d'un texte français ; `speed` multiplie le débit (1 = normal).
    #[must_use]
    pub fn from_text(text: &str, speed: f32) -> Self {
        let speed = if speed > 0.0 { speed } else { 1.0 };
        let mut keys = vec![VisemeKey {
            t: 0.0,
            v: Viseme::Repos,
        }];
        let mut t = 0.05;
        for (v, d) in phonemes_fr(text) {
            let d = d / speed;
            keys.push(VisemeKey { t: t + d * 0.5, v });
            t += d;
        }
        keys.push(VisemeKey {
            t: t + 0.05,
            v: Viseme::Repos,
        });
        Self {
            text: text.to_owned(),
            keys,
            amplitude: Vec::new(),
            rate: 0.0,
            time: 0.0,
        }
    }

    /// Lip sync depuis l'enveloppe d'amplitude d'un son (valeurs ≥ 0, normalisées par le
    /// maximum), échantillonnée à `rate` Hz.
    #[must_use]
    pub fn from_amplitude(envelope: &[f32], rate: f32) -> Self {
        let peak = envelope.iter().copied().fold(0.0f32, f32::max);
        let norm = if peak > 0.0 { peak } else { 1.0 };
        Self {
            text: String::new(),
            keys: Vec::new(),
            amplitude: envelope
                .iter()
                .map(|a| (a / norm).clamp(0.0, 1.0))
                .collect(),
            rate: rate.max(1.0),
            time: 0.0,
        }
    }

    /// Durée totale (s).
    #[must_use]
    pub fn duration(&self) -> f32 {
        if self.amplitude.is_empty() {
            self.keys.last().map_or(0.0, |k| k.t)
        } else {
            self.amplitude.len() as f32 / self.rate.max(1.0)
        }
    }

    /// `true` une fois la phrase terminée.
    #[must_use]
    pub fn finished(&self) -> bool {
        self.time >= self.duration()
    }

    /// Poids des blend shapes de la bouche à l'instant `time`, dans l'ordre de
    /// [`MOUTH_MORPHS`] (interpolation linéaire entre les centres des visèmes).
    #[must_use]
    pub fn weights_at(&self, time: f32) -> [f32; 5] {
        if !self.amplitude.is_empty() {
            let x = (time * self.rate).max(0.0);
            let i = x.floor() as usize;
            let a = self.amplitude.get(i).copied().unwrap_or(0.0);
            let b = self.amplitude.get(i + 1).copied().unwrap_or(0.0);
            let level = a + (b - a) * x.fract();
            return [level, 0.0, level * 0.3, 0.0, 0.0];
        }
        let next = self.keys.iter().position(|k| k.t > time);
        match next {
            None | Some(0) => [0.0; 5],
            Some(n) => {
                let (a, b) = (self.keys[n - 1], self.keys[n]);
                let s = ((time - a.t) / (b.t - a.t).max(1e-4)).clamp(0.0, 1.0);
                let (wa, wb) = (a.v.weights(), b.v.weights());
                std::array::from_fn(|k| wa[k] + (wb[k] - wa[k]) * s)
            }
        }
    }

    /// Poids nommés de la bouche à l'instant courant.
    #[must_use]
    pub fn current_weights(&self) -> [(&'static str, f32); 5] {
        let w = self.weights_at(self.time);
        std::array::from_fn(|k| (MOUTH_MORPHS[k], w[k]))
    }
}

/// Système à pas fixe : avance le temps des [`LipSync`] jusqu'à leur fin.
pub fn advance_lipsync(step: Res<FixedStep>, mut query: Query<&mut LipSync>) {
    for mut lip in &mut query {
        if !lip.finished() {
            lip.time += step.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn french_digraphs() {
        let v: Vec<Viseme> = phonemes_fr("bonjour").into_iter().map(|(v, _)| v).collect();
        assert_eq!(v, [Viseme::M, Viseme::O, Viseme::Ch, Viseme::U, Viseme::L]);
        let v: Vec<Viseme> = phonemes_fr("le beau chapeau")
            .into_iter()
            .map(|(v, _)| v)
            .collect();
        assert!(v.contains(&Viseme::O) && v.contains(&Viseme::Ch));
        // « e » muet final : « belle » = b, è, l (pas de visème pour le « e » final).
        let v: Vec<Viseme> = phonemes_fr("belle").into_iter().map(|(v, _)| v).collect();
        assert_eq!(v, [Viseme::M, Viseme::E, Viseme::L]);
    }

    #[test]
    fn lipsync_moves_the_mouth_then_rests() {
        let lip = LipSync::from_text("Bonjour, ça va ?", 1.0);
        assert!(lip.duration() > 0.5);
        let open = (0..100)
            .map(|i| lip.weights_at(i as f32 * lip.duration() / 100.0)[0])
            .fold(0.0f32, f32::max);
        assert!(open > 0.5, "la bouche s'ouvre ({open})");
        assert_eq!(lip.weights_at(lip.duration() + 1.0), [0.0; 5]);
        assert_eq!(lip.weights_at(0.0), [0.0; 5]);
    }

    #[test]
    fn amplitude_drives_opening() {
        let lip = LipSync::from_amplitude(&[0.0, 0.5, 1.0, 0.0], 10.0);
        assert!((lip.weights_at(0.2)[0] - 1.0).abs() < 1e-6);
        assert!((lip.weights_at(0.15)[0] - 0.75).abs() < 1e-6);
        assert!((lip.duration() - 0.4).abs() < 1e-6);
    }
}
