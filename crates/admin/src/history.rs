//! Historique des états d'un joueur pour le rollback.
//!
//! Le serveur enregistre toutes les `history_interval` secondes les composants
//! sérialisés de chaque joueur (position, `Data` qui porte l'inventaire, stats…). Un
//! rollback réapplique un de ces états par des commandes `SetComponent` (annulables).

use std::collections::{BTreeMap, VecDeque};

/// Composants sérialisés par nom (même forme que `se_ecs::SerializedComponents`).
pub type Components = BTreeMap<String, Value>;

use serde::Serialize;
use serde_json::Value;

/// Un état enregistré.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Snapshot {
    /// Heure (secondes Unix).
    pub at: i64,
    /// Tick du serveur.
    pub tick: u64,
    /// Composants sérialisés (même JSON que les scènes).
    pub components: Components,
}

/// Historique de tous les joueurs (par nom, insensible à la casse).
#[derive(Debug)]
pub struct PlayerHistory {
    keep: usize,
    players: BTreeMap<String, VecDeque<Snapshot>>,
}

impl PlayerHistory {
    /// Garde `keep` états par joueur.
    #[must_use]
    pub fn new(keep: usize) -> Self {
        Self {
            keep: keep.max(1),
            players: BTreeMap::new(),
        }
    }

    fn key(name: &str) -> String {
        name.to_lowercase()
    }

    /// Enregistre un état. Un état identique au précédent n'est pas dupliqué (seule son
    /// heure avance), pour garder une longue mémoire des joueurs immobiles.
    pub fn record(&mut self, name: &str, at: i64, tick: u64, components: Components) {
        let ring = self.players.entry(Self::key(name)).or_default();
        if let Some(last) = ring.back()
            && last.components == components
        {
            return;
        }
        ring.push_back(Snapshot {
            at,
            tick,
            components,
        });
        while ring.len() > self.keep {
            ring.pop_front();
        }
    }

    /// Dernier état enregistré **au plus tard** à `at` (secondes Unix).
    #[must_use]
    pub fn at_or_before(&self, name: &str, at: i64) -> Option<&Snapshot> {
        self.players
            .get(&Self::key(name))?
            .iter()
            .rev()
            .find(|s| s.at <= at)
    }

    /// États d'un joueur, du plus ancien au plus récent.
    #[must_use]
    pub fn snapshots(&self, name: &str) -> Vec<&Snapshot> {
        self.players
            .get(&Self::key(name))
            .map(|r| r.iter().collect())
            .unwrap_or_default()
    }

    /// Noms des joueurs connus de l'historique.
    #[must_use]
    pub fn players(&self) -> Vec<&str> {
        self.players.keys().map(String::as_str).collect()
    }

    /// Oublie un joueur (suppression de compte, RGPD).
    pub fn forget(&mut self, name: &str) -> bool {
        self.players.remove(&Self::key(name)).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn comps(gold: i64) -> Components {
        let mut m = Components::new();
        m.insert("Data".into(), json!({ "inventaire": { "or": gold } }));
        m
    }

    #[test]
    fn rollback_point_and_dedup() {
        let mut h = PlayerHistory::new(3);
        h.record("Bot", 10, 1, comps(5));
        h.record("bot", 15, 2, comps(5)); // identique : ignoré
        h.record("Bot", 20, 3, comps(7));
        h.record("Bot", 30, 4, comps(999));
        assert_eq!(h.snapshots("BOT").len(), 3);
        assert_eq!(h.at_or_before("bot", 25).unwrap().tick, 3);
        assert_eq!(h.at_or_before("bot", 12).unwrap().tick, 1);
        h.record("Bot", 40, 5, comps(1));
        assert!(
            h.at_or_before("bot", 12).is_none(),
            "le plus ancien est sorti"
        );
        assert!(h.forget("bot"));
        assert!(h.snapshots("bot").is_empty());
    }
}
