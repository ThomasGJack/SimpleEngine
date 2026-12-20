//! Bulles au-dessus des têtes, côté client : une par entité, la plus récente gagne.

use std::collections::BTreeMap;

use crate::ChatMessage;

/// Bulle visible.
#[derive(Debug, Clone, PartialEq)]
pub struct Bubble {
    /// Entité au-dessus de laquelle afficher la bulle.
    pub entity: u32,
    /// Texte.
    pub text: String,
    /// Opacité (1.0, puis fondu pendant la dernière seconde).
    pub alpha: f32,
}

/// Bulles actives.
#[derive(Debug, Clone, Default)]
pub struct BubbleBoard {
    bubbles: BTreeMap<u32, (String, f64)>,
}

impl BubbleBoard {
    /// Tableau vide.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Ajoute la bulle d'un message reçu (s'il en a une). `now` en secondes.
    pub fn push(&mut self, message: &ChatMessage, now: f64) {
        if let (Some(from), Some(text), Some(seconds)) =
            (message.from, message.bubble_text(), message.bubble_seconds)
        {
            self.bubbles
                .insert(from, (text, now + f64::from(seconds.max(0.1))));
        }
    }

    /// Bulles encore visibles à `now` (les expirées sont retirées).
    pub fn active(&mut self, now: f64) -> Vec<Bubble> {
        self.bubbles.retain(|_, (_, until)| *until > now);
        self.bubbles
            .iter()
            .map(|(entity, (text, until))| Bubble {
                entity: *entity,
                text: text.clone(),
                alpha: ((until - now) as f32).clamp(0.0, 1.0),
            })
            .collect()
    }
}
