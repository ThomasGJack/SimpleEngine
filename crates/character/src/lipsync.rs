//! Lip sync : ce qu'un personnage est en train de dire. Le composant [`LipSync`] vit dans l'ECS et ne
//! garde que le texte, ou les sons calés sur une voix ; le mouvement de la bouche s'en déduit (voir
//! [`crate::speech`]).

use std::sync::{Arc, OnceLock};

use se_core::FixedStep;
use se_ecs::component::Component;
use se_ecs::system::{Query, Res};
use serde::{Deserialize, Serialize};

use crate::MOUTH_MORPHS;
use crate::speech::sync::LIPS_LEAD;
use crate::speech::{Kind, Language, Mouth, Phone, Speech};

/// Forme de bouche, en dix familles : l'écriture des captures de la voix (Miroir) et des anciennes
/// scènes. La parole elle-même suit les sons ([`Phone`]).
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
}

impl From<Phone> for Viseme {
    fn from(phone: Phone) -> Self {
        let mouth = phone.mouth().0;
        match phone {
            Phone::Pause => Self::Repos,
            Phone::P | Phone::B | Phone::M => Self::M,
            Phone::F | Phone::V => Self::F,
            Phone::Sh | Phone::Zh => Self::Ch,
            Phone::W | Phone::Hy => Self::U,
            Phone::J => Self::I,
            p if p.kind() != Kind::Vowel => Self::L,
            _ if mouth[Mouth::ROUND] > 0.8 => Self::U,
            _ if mouth[Mouth::ROUND] >= 0.5 => Self::O,
            _ if mouth[Mouth::JAW] > 0.5 => Self::A,
            _ if mouth[Mouth::JAW] < 0.22 => Self::I,
            _ => Self::E,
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

/// Mouvement déduit du texte, calculé une fois. Il ne compte ni dans les comparaisons ni dans les
/// fichiers.
#[derive(Debug, Clone, Default)]
struct Ready(OnceLock<Arc<Speech>>);

impl PartialEq for Ready {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Lip sync en cours sur un personnage (composant ECS « LipSync »).
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LipSync {
    /// Texte prononcé.
    #[serde(default)]
    pub text: String,
    /// Langue du texte (« fr », « en »…) ; vide : reconnue d'après le texte.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lang: String,
    /// Débit (1 : conversation) ; 0 vaut 1.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub speed: f32,
    /// Sons calés sur une voix enregistrée (« son:durée en ms ») ; vide : lus dans le texte.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub phones: String,
    /// Son joué avec les lèvres (chemin relatif aux assets), vide sans voix.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub voice: String,
    /// Instant du monde où la phrase commence (s) : en ligne, le client s'y cale. 0 : inconnu.
    #[serde(default, skip_serializing_if = "is_never")]
    pub start: f64,
    /// Visèmes des anciennes scènes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<VisemeKey>,
    /// Enveloppe d'amplitude 0..1 (depuis un son sans texte), échantillonnée à `rate` Hz.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub amplitude: Vec<f32>,
    /// Fréquence de l'enveloppe (Hz).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rate: f32,
    /// Temps écoulé (s), avancé à pas fixe.
    #[serde(default)]
    pub time: f32,
    #[serde(skip)]
    ready: Ready,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // forme demandée par serde
fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

#[allow(clippy::trivially_copy_pass_by_ref)] // forme demandée par serde
fn is_never(v: &f64) -> bool {
    *v == 0.0
}

impl LipSync {
    /// Lip sync d'un texte dans une des treize langues du moteur, reconnue d'après le texte ;
    /// `speed` multiplie le débit (1 = normal).
    #[must_use]
    pub fn from_text(text: &str, speed: f32) -> Self {
        Self {
            text: text.to_owned(),
            speed,
            ..Self::default()
        }
    }

    /// Le même texte, dans une langue choisie.
    #[must_use]
    pub fn in_language(self, language: Language) -> Self {
        Self {
            lang: language.code().to_owned(),
            ready: Ready::default(),
            ..self
        }
    }

    /// Lip sync de sons déjà calés sur une voix.
    #[must_use]
    pub fn from_speech(text: &str, speech: &Speech) -> Self {
        Self {
            text: text.to_owned(),
            phones: speech.write(),
            ..Self::default()
        }
    }

    /// Lip sync depuis l'enveloppe d'amplitude d'un son (valeurs ≥ 0, normalisées par le
    /// maximum), échantillonnée à `rate` Hz.
    #[must_use]
    pub fn from_amplitude(envelope: &[f32], rate: f32) -> Self {
        let peak = envelope.iter().copied().fold(0.0f32, f32::max);
        let norm = if peak > 0.0 { peak } else { 1.0 };
        Self {
            amplitude: envelope
                .iter()
                .map(|a| (a / norm).clamp(0.0, 1.0))
                .collect(),
            rate: rate.max(1.0),
            ..Self::default()
        }
    }

    /// Langue du texte.
    #[must_use]
    pub fn language(&self) -> Language {
        Language::from_code(&self.lang).unwrap_or_else(|| Language::detect(&self.text))
    }

    /// Vérifie la langue et l'écriture des sons.
    ///
    /// # Errors
    /// Ce qui ne se lit pas, et ce qui existe.
    pub fn validate(&self) -> Result<(), crate::CharacterError> {
        if !self.lang.is_empty() && Language::from_code(&self.lang).is_none() {
            return Err(crate::CharacterError::Invalid(format!(
                "langue « {} » inconnue, langues : {}",
                self.lang,
                Language::codes()
            )));
        }
        Speech::read(&self.phones)
            .map(|_| ())
            .map_err(crate::CharacterError::Invalid)
    }

    /// Mouvement de la bouche, calculé au premier appel et gardé tant que le composant n'est pas
    /// remplacé. `None` pour une simple enveloppe d'amplitude ou d'anciens visèmes.
    #[must_use]
    pub fn speech(&self) -> Option<&Speech> {
        if !self.amplitude.is_empty()
            || !self.keys.is_empty()
            || (self.text.is_empty() && self.phones.is_empty())
        {
            return None;
        }
        let speech = self.ready.0.get_or_init(|| {
            let aligned = (!self.phones.is_empty())
                .then(|| Speech::read(&self.phones).ok())
                .flatten();
            let speed = if self.speed > 0.0 { self.speed } else { 1.0 };
            Arc::new(
                aligned.unwrap_or_else(|| Speech::of(&self.text, Some(self.language()), speed)),
            )
        });
        Some(speech)
    }

    /// La phrase finit par un point d'interrogation.
    #[must_use]
    pub fn asks(&self) -> bool {
        self.text.trim_end().ends_with(['?', '？', '؟'])
    }

    /// Durée totale (s).
    #[must_use]
    pub fn duration(&self) -> f32 {
        if let Some(speech) = self.speech() {
            speech.duration()
        } else if self.amplitude.is_empty() {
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

    /// Temps écoulé à l'instant `now` du monde (s) ; sans instant de départ connu, le temps compté à
    /// pas fixe plus `ahead` seconde depuis le dernier pas.
    #[must_use]
    pub fn elapsed(&self, now: f64, ahead: f32) -> f32 {
        if self.start > 0.0 {
            (now - self.start) as f32
        } else {
            self.time + ahead
        }
    }

    /// Famille de bouche à l'instant `time`.
    #[must_use]
    pub fn viseme_at(&self, time: f32) -> Viseme {
        if let Some(speech) = self.speech() {
            return speech
                .index_at(time)
                .map_or(Viseme::Repos, |i| speech.said()[i].phone.into());
        }
        self.keys
            .iter()
            .min_by(|a, b| (a.t - time).abs().total_cmp(&(b.t - time).abs()))
            .map_or(Viseme::Repos, |k| k.v)
    }

    /// Poids des blend shapes de la bouche à l'instant `time`, dans l'ordre de [`MOUTH_MORPHS`].
    #[must_use]
    pub fn weights_at(&self, time: f32) -> [f32; 5] {
        if let Some(speech) = self.speech() {
            let m = speech.mouth_at(time + LIPS_LEAD).0;
            return [
                // Lèvres jointes : la bouche n'est pas ouverte, même si la mâchoire l'est un peu.
                m[Mouth::JAW] * (1.0 - m[Mouth::CLOSED]),
                m[Mouth::ROUND],
                m[Mouth::SPREAD],
                m[Mouth::CLOSED],
                m[Mouth::TEETH],
            ];
        }
        if !self.amplitude.is_empty() {
            let x = (time * self.rate).max(0.0);
            let i = x.floor() as usize;
            let a = self.amplitude.get(i).copied().unwrap_or(0.0);
            let b = self.amplitude.get(i + 1).copied().unwrap_or(0.0);
            let level = a + (b - a) * x.fract();
            return [level, 0.0, level * 0.3, 0.0, 0.0];
        }
        match self.keys.iter().position(|k| k.t > time) {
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
    fn lipsync_moves_the_mouth_then_rests() {
        let lip = LipSync::from_text("Bonjour, ça va ?", 1.0);
        assert!(lip.duration() > 0.5 && lip.asks());
        let open = (0..100)
            .map(|i| lip.weights_at(i as f32 * lip.duration() / 100.0)[0])
            .fold(0.0f32, f32::max);
        assert!(open > 0.5, "la bouche s'ouvre ({open})");
        assert_eq!(lip.weights_at(lip.duration() + 1.0), [0.0; 5]);
    }

    #[test]
    fn amplitude_drives_opening() {
        let lip = LipSync::from_amplitude(&[0.0, 0.5, 1.0, 0.0], 10.0);
        assert!((lip.weights_at(0.2)[0] - 1.0).abs() < 1e-6);
        assert!((lip.weights_at(0.15)[0] - 0.75).abs() < 1e-6);
        assert!((lip.duration() - 0.4).abs() < 1e-6);
    }

    #[test]
    fn old_scenes_and_new_ones_read() {
        let old: LipSync = serde_json::from_str(
            r#"{"text":"a","keys":[{"t":0.0,"v":"repos"},{"t":0.1,"v":"a"},{"t":0.2,"v":"repos"}],"time":0.0}"#,
        )
        .unwrap();
        assert!(old.speech().is_none() && old.weights_at(0.1)[0] > 0.8);
        let aligned = LipSync::from_speech("Papa", &Speech::of("Papa", None, 1.0));
        let again: LipSync =
            serde_json::from_str(&serde_json::to_string(&aligned).unwrap()).unwrap();
        assert!(again.validate().is_ok() && (again.duration() - aligned.duration()).abs() < 1e-6);
        let wrong = LipSync {
            lang: "xx".into(),
            ..LipSync::default()
        };
        assert!(wrong.validate().unwrap_err().to_string().contains("fr, en"));
    }
}
