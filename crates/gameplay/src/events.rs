//! Évènements de gameplay (objet fabriqué, échange, quête terminée…), lus par les quêtes,
//! les scripts (`events.since`) et l'IA (outil MCP `events_since`).

use std::collections::VecDeque;

use bevy_ecs::resource::Resource;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Nombre d'évènements gardés en mémoire.
pub const EVENT_CAPACITY: usize = 4096;

/// Un évènement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameEvent {
    /// Numéro croissant (attribué à la publication).
    pub seq: u64,
    /// Tick de publication.
    pub tick: u64,
    /// Genre, ex. `item_crafted`, `trade`, `quest_completed`.
    pub kind: String,
    /// Détails.
    pub data: Value,
}

/// Journal circulaire des derniers évènements.
#[derive(Resource, Debug, Default)]
pub struct GameEvents {
    next: u64,
    events: VecDeque<GameEvent>,
}

impl GameEvents {
    /// Publie un évènement (numéroté ici).
    pub fn push(&mut self, mut event: GameEvent) {
        self.next += 1;
        event.seq = self.next;
        if self.events.len() == EVENT_CAPACITY {
            self.events.pop_front();
        }
        self.events.push_back(event);
    }

    /// Évènements de numéro strictement supérieur à `seq`.
    pub fn since(&self, seq: u64) -> impl Iterator<Item = &GameEvent> {
        self.events.iter().filter(move |e| e.seq > seq)
    }

    /// Numéro du dernier évènement publié.
    #[must_use]
    pub fn last_seq(&self) -> u64 {
        self.next
    }
}
