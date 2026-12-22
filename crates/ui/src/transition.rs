//! Transitions entre écrans (phase 144) : un écran apparaît et disparaît en douceur.
//!
//! Dans un `.seui` : `"transition": "slide_up"` ou
//! `"transition": { "kind": "zoom", "seconds": 0.3 }`. Sans rien écrire, un écran apparaît en
//! fondu. Une transition ne bloque jamais les entrées : le joueur peut cliquer tout de suite.

use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Durée par défaut (secondes).
pub const DEFAULT_TRANSITION_SECONDS: f32 = 0.16;
/// Durée maximale (secondes) : au-delà, l'interface paraît lente.
pub const MAX_TRANSITION_SECONDS: f32 = 2.0;
/// Trajet d'un écran qui glisse (unités virtuelles).
const SLIDE: f32 = 48.0;
/// Taille de départ d'un écran qui grandit.
const ZOOM: f32 = 0.92;

/// Manière d'apparaître ; l'écran disparaît par le chemin inverse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionKind {
    /// Affiché d'un coup.
    None,
    /// Fondu.
    #[default]
    Fade,
    /// Arrive par le bas en montant.
    SlideUp,
    /// Arrive par le haut en descendant.
    SlideDown,
    /// Arrive par la droite.
    SlideLeft,
    /// Arrive par la gauche.
    SlideRight,
    /// Grandit légèrement.
    Zoom,
}

impl TransitionKind {
    /// Noms acceptés dans un `.seui`.
    pub const NAMES: &'static [&'static str] = &[
        "none",
        "fade",
        "slide_up",
        "slide_down",
        "slide_left",
        "slide_right",
        "zoom",
    ];
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Full {
    kind: TransitionKind,
    #[serde(default = "default_seconds")]
    seconds: f32,
}

fn default_seconds() -> f32 {
    DEFAULT_TRANSITION_SECONDS
}

/// Transition d'un écran.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Transition {
    /// Manière.
    pub kind: TransitionKind,
    /// Durée en secondes.
    pub seconds: f32,
}

/// Un nom seul (`"zoom"`) ou un objet (`{"kind": "zoom", "seconds": 0.3}`). Écrit à la main : un
/// enum sans étiquette lit mal les nombres décimaux de `serde_json` (`arbitrary_precision`).
impl<'de> Deserialize<'de> for Transition {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Written;
        impl<'de> serde::de::Visitor<'de> for Written {
            type Value = Transition;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(
                    f,
                    "une transition ({}) ou {{\"kind\": …, \"seconds\": …}}",
                    TransitionKind::NAMES.join(", ")
                )
            }

            fn visit_str<E: serde::de::Error>(self, name: &str) -> Result<Transition, E> {
                let kind =
                    TransitionKind::deserialize(serde::de::value::StrDeserializer::new(name))?;
                Ok(Transition {
                    kind,
                    ..Transition::default()
                })
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                map: A,
            ) -> Result<Transition, A::Error> {
                let Full { kind, seconds } =
                    Full::deserialize(serde::de::value::MapAccessDeserializer::new(map))?;
                Ok(Transition { kind, seconds })
            }
        }
        deserializer.deserialize_any(Written)
    }
}

impl Default for Transition {
    fn default() -> Self {
        Self {
            kind: TransitionKind::default(),
            seconds: DEFAULT_TRANSITION_SECONDS,
        }
    }
}

/// Transformation d'un écran entier au moment du dessin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Effect {
    /// Opacité (0 à 1).
    pub alpha: f32,
    /// Décalage en unités virtuelles (Y vers le bas).
    pub offset: Vec2,
    /// Taille, autour du centre de l'écran.
    pub scale: f32,
}

impl Effect {
    /// Écran posé, sans transformation.
    pub const NONE: Self = Self {
        alpha: 1.0,
        offset: Vec2::ZERO,
        scale: 1.0,
    };
}

impl Transition {
    /// Vérifie la durée.
    ///
    /// # Errors
    /// Message avec les bornes.
    pub fn validate(&self) -> Result<(), String> {
        if self.seconds.is_finite() && (0.0..=MAX_TRANSITION_SECONDS).contains(&self.seconds) {
            Ok(())
        } else {
            Err(format!(
                "durée de transition {} s hors bornes (de 0 à {MAX_TRANSITION_SECONDS} s)",
                self.seconds
            ))
        }
    }

    /// Effet à l'avancement `progress` (0 = absent, 1 = posé).
    #[must_use]
    pub fn effect(&self, progress: f32) -> Effect {
        let p = progress.clamp(0.0, 1.0);
        if p >= 1.0 || self.kind == TransitionKind::None {
            return Effect::NONE;
        }
        // Départ rapide, arrivée douce.
        let eased = 1.0 - (1.0 - p).powi(3);
        let left = 1.0 - eased;
        let mut effect = Effect {
            alpha: eased,
            ..Effect::NONE
        };
        match self.kind {
            TransitionKind::None | TransitionKind::Fade => {}
            TransitionKind::SlideUp => effect.offset.y = SLIDE * left,
            TransitionKind::SlideDown => effect.offset.y = -SLIDE * left,
            TransitionKind::SlideLeft => effect.offset.x = SLIDE * left,
            TransitionKind::SlideRight => effect.offset.x = -SLIDE * left,
            TransitionKind::Zoom => effect.scale = ZOOM + (1.0 - ZOOM) * eased,
        }
        effect
    }

    /// Avancement gagné en `dt` secondes.
    #[must_use]
    pub fn step(&self, dt: f32) -> f32 {
        if self.kind == TransitionKind::None || self.seconds <= 0.0 {
            1.0
        } else {
            dt.max(0.0) / self.seconds
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_short_or_with_a_duration() {
        let short: Transition = serde_json::from_str("\"slide_up\"").unwrap();
        assert_eq!(short.kind, TransitionKind::SlideUp);
        assert_eq!(short.seconds, DEFAULT_TRANSITION_SECONDS);
        let full: Transition = serde_json::from_str(r#"{"kind": "zoom", "seconds": 0.5}"#).unwrap();
        assert_eq!(full.seconds, 0.5);
        let again: Transition =
            serde_json::from_str(&serde_json::to_string(&full).unwrap()).unwrap();
        assert_eq!(again, full);
        for name in TransitionKind::NAMES {
            serde_json::from_str::<Transition>(&format!("\"{name}\"")).unwrap();
        }
        assert!(
            Transition {
                seconds: 9.0,
                ..full
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn effects_end_exactly_in_place() {
        for name in TransitionKind::NAMES {
            let t: Transition = serde_json::from_str(&format!("\"{name}\"")).unwrap();
            assert_eq!(t.effect(1.0), Effect::NONE, "{name}");
            let (early, late) = (t.effect(0.2), t.effect(0.8));
            assert!(early.alpha <= late.alpha && late.alpha <= 1.0);
            assert!(early.offset.length() >= late.offset.length());
        }
    }
}
