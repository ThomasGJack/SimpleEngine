//! Émotes : un clip ponctuel joué par-dessus l'animation de base (couche, masque d'os
//! facultatif), avec fondu d'entrée et de sortie. Le composant est retiré à la fin du clip :
//! retour automatique à l'animation de base.
//!
//! Phase 125 : une émote agit (événements, déplacement porté par le clip, voir
//! [`crate::action`]) et son temps est ancré sur le tick du serveur ([`EmoteClock`]) : tous les
//! clients affichent la même image au même tick.

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

fn one() -> f32 {
    1.0
}
fn yes() -> bool {
    true
}
fn default_fade() -> f32 {
    0.25
}

/// Ancre du temps d'une émote sur les ticks du serveur : au tick `tick`, le clip est à `time`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmoteClock {
    /// Tick de l'ancre.
    pub tick: u64,
    /// Instant du clip à ce tick (s).
    pub time: f32,
    /// Vitesse de lecture depuis ce tick.
    pub speed: f32,
    /// Ticks par seconde du serveur.
    pub rate: f32,
}

impl EmoteClock {
    /// Instant du clip au tick `tick` (fractionnaire) ; négatif avant le départ.
    #[must_use]
    pub fn time_at(&self, tick: f64) -> f32 {
        let elapsed = (tick - self.tick as f64) / f64::from(self.rate.max(1e-3));
        (f64::from(self.time) + elapsed * f64::from(self.speed)) as f32
    }
}

/// Composant « Emote ».
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Emote {
    /// Clip (ex. « salut »), ou `chemin.glb#clip`.
    pub clip: String,
    /// Temps écoulé (s), avancé à pas fixe.
    #[serde(default)]
    pub time: f32,
    /// Vitesse de lecture.
    #[serde(default = "one")]
    pub speed: f32,
    /// Os racines de la couche (ex. `["torse"]` = haut du corps) ; vide = tout le corps.
    #[serde(default)]
    pub mask: Vec<String>,
    /// Durée des fondus d'entrée et de sortie (s).
    #[serde(default = "default_fade")]
    pub fade: f32,
    /// Applique le déplacement porté par le clip (phase 125).
    #[serde(default = "yes")]
    pub root_motion: bool,
    /// Temps ancré sur les ticks du serveur (calculé par l'autorité).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<EmoteClock>,
}

impl Emote {
    /// Émote `clip` sur tout le corps.
    #[must_use]
    pub fn new(clip: impl Into<String>) -> Self {
        Self {
            clip: clip.into(),
            time: 0.0,
            speed: 1.0,
            mask: Vec::new(),
            fade: default_fade(),
            root_motion: true,
            clock: None,
        }
    }

    /// Poids de la couche à `time` pour un clip de `duration` secondes.
    #[must_use]
    pub fn weight_at(&self, time: f32, duration: f32) -> f32 {
        if self.fade <= 0.0 {
            return if (0.0..=duration).contains(&time) {
                1.0
            } else {
                0.0
            };
        }
        (time / self.fade)
            .min((duration - time) / self.fade)
            .clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fades_in_and_out() {
        let e = Emote::new("salut");
        assert_eq!(e.weight_at(0.0, 2.0), 0.0);
        assert!((e.weight_at(0.125, 2.0) - 0.5).abs() < 1e-6);
        assert_eq!(e.weight_at(1.0, 2.0), 1.0);
        assert_eq!(e.weight_at(2.0, 2.0), 0.0);
        let json: Emote = serde_json::from_str(r#"{"clip":"salut","mask":["torse"]}"#).unwrap();
        assert_eq!(json.mask, vec!["torse"]);
    }
}
