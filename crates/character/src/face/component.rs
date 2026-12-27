//! Composant « Expression » : ce que ressent un personnage. Les instants y sont ceux du monde (en
//! secondes) : le visage de n'importe quel moment s'en déduit, sans rien enregistrer ni envoyer à
//! chaque pas.

use std::collections::BTreeMap;

use se_ecs::component::Component;
use serde::{Deserialize, Serialize};

use super::emotion::{Emotion, Step};
use super::gaze::{Activity, ease};
use super::muscles::Muscle;
use crate::CharacterError;

/// Une émotion qui monte, tient et retombe.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feeling {
    /// Émotion.
    pub emotion: Emotion,
    /// Force, 0 à 1.
    #[serde(default = "full")]
    pub strength: f32,
    /// Instant du monde où elle commence (s).
    #[serde(default)]
    pub start: f64,
    /// Montée (s).
    #[serde(default = "rise")]
    pub rise: f32,
    /// Durée (s) une fois montée ; absente : jusqu'à ce qu'on la retire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<f32>,
    /// Retombée (s).
    #[serde(default = "fall")]
    pub fall: f32,
}

fn full() -> f32 {
    1.0
}

fn rise() -> f32 {
    0.4
}

fn fall() -> f32 {
    1.2
}

/// Montée et descente du sang au visage (s) : la rougeur atteint son plus haut en quelques secondes et
/// part plus lentement (mesures de température des joues, P. Drummond, 1999).
const BLOOD: [f32; 2] = [4.0, 12.0];

impl Feeling {
    /// Émotion avec sa montée, sa durée et sa retombée habituelles.
    #[must_use]
    pub fn new(emotion: Emotion, strength: f32, start: f64) -> Self {
        let [rise, hold, fall] = emotion.recipe().timing;
        Self {
            emotion,
            strength,
            start,
            rise,
            hold: Some(hold),
            fall,
        }
    }

    /// La même, qui dure tant qu'on ne la retire pas.
    #[must_use]
    pub fn lasting(self) -> Self {
        Self { hold: None, ..self }
    }

    /// Instant où elle commence à retomber.
    fn end(&self) -> Option<f64> {
        self.hold
            .map(|h| self.start + f64::from(self.rise.max(0.0) + h.max(0.0)))
    }

    /// Force à l'instant `now`.
    #[must_use]
    pub fn level(&self, now: f64) -> f32 {
        let up = ease((now - self.start) as f32 / self.rise.max(1e-3));
        let down = self
            .end()
            .map_or(0.0, |e| ease((now - e) as f32 / self.fall.max(1e-3)));
        if now < self.start {
            0.0
        } else {
            self.strength.clamp(0.0, 1.0) * (up - down).max(0.0)
        }
    }

    /// Part de la rougeur ou de la pâleur atteinte à l'instant `now`.
    #[must_use]
    pub fn flush(&self, now: f64) -> f32 {
        if now < self.start {
            return 0.0;
        }
        let filled = |t: f64| 1.0 - (-(t.max(0.0) as f32) * 2.0 / BLOOD[0]).exp();
        let level = match self.end() {
            Some(e) if now > e => {
                filled(e - self.start) * (-((now - e) as f32) * 2.0 / BLOOD[1]).exp()
            }
            _ => filled(now - self.start),
        };
        level * self.strength.clamp(0.0, 1.0)
    }

    /// Il n'en reste rien, pas même la rougeur.
    #[must_use]
    pub fn over(&self, now: f64) -> bool {
        self.end()
            .is_some_and(|e| now > e + f64::from(self.fall.max(BLOOD[1] * 2.0)))
    }
}

/// Ce que ressent et fait un visage (composant ECS « Expression »).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expression {
    /// Émotions en cours ; elles se mélangent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub feelings: Vec<Feeling>,
    /// Muscles réglés à la main (0 à 1), ajoutés aux émotions : « sourire », « sourcil_bas_g »…
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub muscles: BTreeMap<String, f32>,
    /// Activité : elle règle les clignements et le trajet des yeux.
    #[serde(default)]
    pub activity: Activity,
}

/// Émotions gardées à la fois : les plus anciennes finies partent d'abord.
const MOST: usize = 12;

impl Expression {
    /// Ajoute une émotion ; la même encore en cours est remplacée, pour ne pas compter double.
    pub fn feel(&mut self, feeling: Feeling, now: f64) {
        self.feelings.retain(|f| !f.over(now));
        for old in self
            .feelings
            .iter_mut()
            .filter(|f| f.emotion == feeling.emotion && f.start <= feeling.start)
        {
            // L'ancienne retombe pendant que la nouvelle monte.
            let since = (feeling.start - old.start) as f32 - old.rise;
            if old.hold.is_none_or(|h| h > since) {
                old.hold = Some(since.max(0.0));
                old.fall = old.fall.min(feeling.rise.max(0.1));
            }
        }
        self.feelings.push(feeling);
        if self.feelings.len() > MOST {
            self.feelings.remove(0);
        }
    }

    /// Joue des étapes (voir [`super::read_emotions`]) sur `length` secondes à partir de `start` :
    /// parts égales, chacune retombe quand la suivante monte ; la dernière tient encore 1 s.
    pub fn play(&mut self, steps: &[Step], start: f64, length: f32) {
        let share = length.max(0.5) / steps.len().max(1) as f32;
        for (k, step) in steps.iter().enumerate() {
            let last = k + 1 == steps.len();
            for (emotion, strength) in step {
                let usual = emotion.recipe().timing;
                let rise = usual[0].min(share * 0.4);
                let hold = (share - rise + if last { 1.0 } else { 0.0 }).max(0.1);
                self.feel(
                    Feeling {
                        emotion: *emotion,
                        strength: *strength,
                        start: start + f64::from(share * k as f32),
                        rise,
                        hold: Some(hold),
                        fall: if last { usual[2] } else { usual[2].min(0.7) },
                    },
                    start,
                );
            }
        }
    }

    /// Fait retomber toutes les émotions à partir de `now`.
    pub fn calm(&mut self, now: f64) {
        self.feelings.retain(|f| f.start <= now && !f.over(now));
        for f in &mut self.feelings {
            let since = ((now - f.start) as f32 - f.rise).max(0.0);
            f.hold = Some(f.hold.map_or(since, |h| h.min(since)));
        }
    }

    /// Vérifie les nombres et les noms de muscles.
    ///
    /// # Errors
    /// Muscle inconnu (la liste est donnée), nombre hors de ses bornes.
    pub fn validate(&self) -> Result<(), CharacterError> {
        for (name, value) in &self.muscles {
            if Muscle::named(name).is_empty() {
                return Err(CharacterError::Invalid(format!(
                    "muscle « {name} » inconnu ; muscles : {} (ajouter _g ou _d pour un seul côté)",
                    Muscle::names().join(", ")
                )));
            }
            if !(0.0..=1.0).contains(value) {
                return Err(CharacterError::Invalid(format!(
                    "muscle « {name} » à {value} : il va de 0 à 1"
                )));
            }
        }
        for f in &self.feelings {
            let times = [f.strength, f.rise, f.fall, f.hold.unwrap_or(0.0)];
            if times.iter().any(|v| !v.is_finite() || *v < 0.0) || !f.start.is_finite() {
                return Err(CharacterError::Invalid(format!(
                    "émotion « {} » : force et durées sont des nombres positifs",
                    f.emotion.key()
                )));
            }
        }
        Ok(())
    }

    /// Force de chaque émotion à l'instant `now`, dans l'ordre de [`Emotion::ALL`].
    #[must_use]
    pub fn levels(&self, now: f64) -> [f32; 8] {
        let mut out = [0.0f32; 8];
        for f in &self.feelings {
            let v = &mut out[f.emotion as usize];
            *v = v.max(f.level(now));
        }
        out
    }

    /// Sang au visage à l'instant `now` : 1 tout rouge, -1 tout pâle.
    #[must_use]
    pub fn blood(&self, now: f64) -> f32 {
        let sum: f32 = self
            .feelings
            .iter()
            .map(|f| f.emotion.recipe().blood * f.flush(now))
            .sum();
        sum.clamp(-1.0, 1.0)
    }
}
