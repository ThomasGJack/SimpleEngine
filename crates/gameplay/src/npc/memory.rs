//! Mémoire des PNJ « LLM » : souvenirs notés (importance), rappel par mots-clés + récence,
//! et prompt prêt à envoyer au modèle. Le moteur n'embarque pas de LLM (décision « client
//! MCP externe ») : l'IA connectée lit le prompt (`npc.talk`), rédige la réplique et la
//! confie au PNJ (`npc.say`), qui s'en souvient.

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

use crate::tx::GameComponent;

/// Souvenirs gardés par PNJ (les moins importants et les plus anciens partent d'abord).
pub const MEMORY_CAPACITY: usize = 64;

/// Un souvenir.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryEntry {
    /// Tick.
    pub tick: u64,
    /// Texte.
    pub text: String,
    /// Importance (1 à 10).
    pub importance: u8,
}

/// Personnalité et souvenirs d'un PNJ conversationnel.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NpcMemory {
    /// Personnalité (« forgeron bourru, aime les histoires de mer »).
    pub persona: String,
    /// Souvenirs.
    pub entries: Vec<MemoryEntry>,
}

impl GameComponent for NpcMemory {
    const NAME: &'static str = "NpcMemory";
}

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 2)
        .map(str::to_lowercase)
        .collect()
}

impl NpcMemory {
    /// Ajoute un souvenir (oublie le moins utile au-delà de la capacité).
    pub fn remember(&mut self, tick: u64, text: &str, importance: u8) {
        self.entries.push(MemoryEntry {
            tick,
            text: text.to_owned(),
            importance: importance.clamp(1, 10),
        });
        if self.entries.len() > MEMORY_CAPACITY {
            let worst = self
                .entries
                .iter()
                .enumerate()
                .min_by_key(|(_, e)| (e.importance, e.tick))
                .map_or(0, |(i, _)| i);
            self.entries.remove(worst);
        }
    }

    /// Souvenirs les plus pertinents pour `query` : mots communs × 3 + importance + récence.
    #[must_use]
    pub fn recall(&self, query: &str, now: u64, limit: usize) -> Vec<&MemoryEntry> {
        let q = words(query);
        let mut scored: Vec<(f32, &MemoryEntry)> = self
            .entries
            .iter()
            .map(|e| {
                let common = words(&e.text).iter().filter(|w| q.contains(w)).count() as f32;
                let age_h = now.saturating_sub(e.tick) as f32 / 72_000.0;
                (
                    common * 3.0 + f32::from(e.importance) * 0.5 + 2.0 / (1.0 + age_h),
                    e,
                )
            })
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.tick.cmp(&a.1.tick)));
        scored.into_iter().take(limit).map(|(_, e)| e).collect()
    }
}
