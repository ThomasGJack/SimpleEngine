//! Historique des états d'un joueur pour le rollback.
//!
//! Le serveur enregistre toutes les `history_interval` secondes les composants
//! sérialisés de chaque joueur (position, `Data` qui porte l'inventaire, stats…). Un
//! rollback réapplique un de ces états par des commandes `SetComponent` (annulables).
//!
//! Seuls les composants qui ont changé depuis l'état précédent sont gardés, en texte :
//! 1000 joueurs qui marchent pendant 30 minutes tiennent dans quelques dizaines de Mo.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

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

/// Composants en texte JSON, par nom.
type Texts = BTreeMap<Arc<str>, Box<str>>;

/// Nouveau texte d'un composant (`None` : composant retiré).
type Part = (Arc<str>, Option<Box<str>>);

/// Ce qui a changé depuis l'état précédent.
#[derive(Debug)]
struct Change {
    at: i64,
    tick: u64,
    parts: Box<[Part]>,
}

impl Change {
    fn apply(self, state: &mut Texts) {
        for (name, text) in self.parts {
            match text {
                Some(text) => state.insert(name, text),
                None => state.remove(&name),
            };
        }
    }
}

/// États d'un joueur : le plus ancien en entier, puis les changements.
#[derive(Debug, Default)]
struct Timeline {
    oldest: Texts,
    latest: Texts,
    /// Le premier porte l'heure de `oldest` et aucun composant.
    changes: VecDeque<Change>,
    /// Dernier passage du joueur (secondes Unix).
    seen: i64,
}

impl Timeline {
    /// États reconstruits jusqu'à `count`, du plus ancien au plus récent.
    fn walk(&self, count: usize, mut visit: impl FnMut(&Change, &BTreeMap<&str, &str>)) {
        let mut state: BTreeMap<&str, &str> =
            self.oldest.iter().map(|(k, v)| (&**k, &**v)).collect();
        for change in self.changes.iter().take(count) {
            for (name, text) in &change.parts {
                match text {
                    Some(text) => state.insert(name, text),
                    None => state.remove(&**name),
                };
            }
            visit(change, &state);
        }
    }
}

fn snapshot(change: &Change, state: &BTreeMap<&str, &str>) -> Snapshot {
    Snapshot {
        at: change.at,
        tick: change.tick,
        components: state
            .iter()
            .map(|(name, text)| {
                let value = serde_json::from_str(text).unwrap_or_default();
                ((*name).to_owned(), value)
            })
            .collect(),
    }
}

/// Historique de tous les joueurs (par nom, insensible à la casse).
#[derive(Debug)]
pub struct PlayerHistory {
    keep: usize,
    /// Noms de composants, partagés par tous les joueurs.
    names: BTreeMap<String, Arc<str>>,
    players: BTreeMap<String, Timeline>,
}

impl PlayerHistory {
    /// Garde `keep` états par joueur.
    #[must_use]
    pub fn new(keep: usize) -> Self {
        Self {
            keep: keep.max(1),
            names: BTreeMap::new(),
            players: BTreeMap::new(),
        }
    }

    fn key(name: &str) -> String {
        name.to_lowercase()
    }

    /// Enregistre un état. Un état identique au précédent n'est pas dupliqué, pour garder une
    /// longue mémoire des joueurs immobiles.
    pub fn record(&mut self, name: &str, at: i64, tick: u64, components: &Components) {
        let line = self.players.entry(Self::key(name)).or_default();
        line.seen = at;
        let mut parts: Vec<Part> = Vec::new();
        for (name, value) in components {
            let text = value.to_string();
            if line.latest.get(name.as_str()).map(|t| &**t) == Some(text.as_str()) {
                continue;
            }
            let shared = match self.names.get(name) {
                Some(shared) => Arc::clone(shared),
                None => {
                    let shared: Arc<str> = name.as_str().into();
                    self.names.insert(name.clone(), Arc::clone(&shared));
                    shared
                }
            };
            parts.push((shared, Some(text.into())));
        }
        for name in line.latest.keys() {
            if !components.contains_key(&**name) {
                parts.push((Arc::clone(name), None));
            }
        }
        let first = line.changes.is_empty();
        if parts.is_empty() && !first {
            return;
        }
        for (name, text) in &parts {
            match text {
                Some(text) => line.latest.insert(Arc::clone(name), text.clone()),
                None => line.latest.remove(name),
            };
        }
        if first {
            line.oldest.clone_from(&line.latest);
            parts.clear();
        }
        line.changes.push_back(Change {
            at,
            tick,
            parts: parts.into(),
        });
        while line.changes.len() > self.keep {
            line.changes.pop_front();
            // Le suivant devient le plus ancien : son état passe en entier dans `oldest`.
            if let Some(next) = line.changes.front_mut() {
                let (at, tick) = (next.at, next.tick);
                let next = std::mem::replace(
                    next,
                    Change {
                        at,
                        tick,
                        parts: Box::default(),
                    },
                );
                next.apply(&mut line.oldest);
            }
        }
    }

    /// Oublie les joueurs partis, sans passage depuis `before` (secondes Unix).
    pub fn forget_absent(&mut self, before: i64) {
        self.players.retain(|_, line| line.seen >= before);
    }

    /// Dernier état enregistré **au plus tard** à `at` (secondes Unix).
    #[must_use]
    pub fn at_or_before(&self, name: &str, at: i64) -> Option<Snapshot> {
        let line = self.players.get(&Self::key(name))?;
        let last = line.changes.iter().rposition(|c| c.at <= at)?;
        let (mut index, mut found) = (0, None);
        line.walk(last + 1, |change, state| {
            if index == last {
                found = Some(snapshot(change, state));
            }
            index += 1;
        });
        found
    }

    /// États d'un joueur, du plus ancien au plus récent.
    #[must_use]
    pub fn snapshots(&self, name: &str) -> Vec<Snapshot> {
        let mut all = Vec::new();
        if let Some(line) = self.players.get(&Self::key(name)) {
            line.walk(usize::MAX, |change, state| {
                all.push(snapshot(change, state));
            });
        }
        all
    }

    /// Nombre d'états gardés pour un joueur.
    #[must_use]
    pub fn count(&self, name: &str) -> usize {
        self.players
            .get(&Self::key(name))
            .map_or(0, |line| line.changes.len())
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
        h.record("Bot", 10, 1, &comps(5));
        h.record("bot", 15, 2, &comps(5)); // identique : ignoré
        h.record("Bot", 20, 3, &comps(7));
        h.record("Bot", 30, 4, &comps(999));
        assert_eq!(h.snapshots("BOT").len(), 3);
        assert_eq!(h.at_or_before("bot", 25).unwrap().tick, 3);
        assert_eq!(h.at_or_before("bot", 12).unwrap().tick, 1);
        h.record("Bot", 40, 5, &comps(1));
        assert!(
            h.at_or_before("bot", 12).is_none(),
            "le plus ancien est sorti"
        );
        assert!(h.forget("bot"));
        assert!(h.snapshots("bot").is_empty());
    }

    #[test]
    fn states_come_back_exactly() {
        let mut h = PlayerHistory::new(4);
        let states: Vec<Components> = (0..12_i32)
            .map(|i| {
                let mut c = comps(i64::from(i / 5));
                let x = f64::from(i as f32 * 0.1);
                c.insert("Transform".into(), json!({ "translation": [x, -x] }));
                if i % 3 == 0 {
                    c.insert("Health".into(), json!(i));
                }
                c
            })
            .collect();
        for (i, c) in states.iter().enumerate() {
            h.record("Ana", i as i64, i as u64, c);
            let kept = h.snapshots("ana");
            let first = (i + 1).saturating_sub(4);
            let expected: Vec<&Components> = states[first..=i].iter().collect();
            let got: Vec<&Components> = kept.iter().map(|s| &s.components).collect();
            assert_eq!(got, expected, "après {i}");
            assert_eq!(h.count("ANA"), kept.len());
        }
        assert_eq!(h.at_or_before("ana", 9).unwrap().components, states[9]);
    }

    #[test]
    fn only_changes_are_kept_and_the_absent_are_forgotten() {
        let mut h = PlayerHistory::new(360);
        let mut c = comps(3);
        c.insert("Long".into(), json!("x".repeat(5_000)));
        for i in 0..1_000 {
            c.insert("Transform".into(), json!([i, i]));
            h.record("Ana", i, 0, &c);
        }
        let line = &h.players["ana"];
        assert_eq!(line.changes.len(), 360);
        assert!(line.changes.iter().all(|c| c.parts.len() <= 1));
        h.record("Zoé", 10, 0, &c);
        h.forget_absent(500);
        assert_eq!(h.players(), ["ana"]);
    }
}
