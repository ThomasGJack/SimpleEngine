//! Durées des chargements précédents sur cette machine.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::progress::steps;

/// Fichier des durées, dans le dossier du joueur.
pub const TIMINGS_FILE: &str = "chargement.json";
const VERSION: u32 = 1;
/// Chargements gardés.
const MOST: usize = 64;

/// Durées d'un premier lancement (s), quand rien n'a encore été mesuré.
const FIRST: [(&str, f64); 9] = [
    (steps::DOWNLOAD, 8.0),
    (steps::CONNECT, 0.5),
    (steps::SCENE, 0.3),
    (steps::ENGINE, 1.0),
    (steps::MODELS, 3.0),
    (steps::TEXTURES, 0.5),
    (steps::SOUNDS, 0.3),
    (steps::SHADERS, 4.0),
    (steps::PREPARE, 1.0),
];

/// Part d'une étape faite à un instant.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Moment {
    /// De 0 à 1.
    pub share: f64,
    /// Secondes depuis le début du chargement.
    pub at: f64,
}

/// Déroulement d'une étape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct StepTiming {
    /// Début (s).
    pub start: f64,
    /// Fin (s).
    pub end: f64,
    /// Nombre compté, 0 si inconnu.
    #[serde(default)]
    pub total: f64,
    /// Avancement au fil du temps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curve: Vec<Moment>,
}

impl StepTiming {
    /// Instant où la part `share` était faite.
    pub(crate) fn at(&self, share: f64) -> f64 {
        let share = share.clamp(0.0, 1.0);
        let (mut from, mut to) = ((0.0, self.start), (1.0, self.end));
        for m in &self.curve {
            if m.share <= share {
                from = (m.share, m.at);
            } else {
                to = (m.share, m.at);
                break;
            }
        }
        let width: f64 = to.0 - from.0;
        if width <= 0.0 {
            return from.1;
        }
        from.1 + (to.1 - from.1) * (share - from.0) / width
    }
}

/// Déroulement d'un chargement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Timeline {
    /// Durée totale (s).
    pub total: f64,
    /// Étapes.
    pub steps: BTreeMap<String, StepTiming>,
}

impl Timeline {
    fn is_sound(&self) -> bool {
        let good = |v: f64| v.is_finite() && v >= 0.0;
        good(self.total)
            && self.steps.values().all(|s| {
                good(s.start)
                    && good(s.end)
                    && good(s.total)
                    && s.start <= s.end
                    && s.curve.iter().all(|m| good(m.share) && good(m.at))
            })
    }

    /// Retire l'étape `id`, qui n'aura pas lieu : les suivantes commencent plus tôt.
    pub(crate) fn skip(&mut self, id: &str) {
        let Some(gone) = self.steps.remove(id) else {
            return;
        };
        let (from, spared) = (gone.end, gone.end - gone.start);
        for step in self.steps.values_mut().filter(|s| s.start >= from) {
            step.start -= spared;
            step.end -= spared;
            for moment in &mut step.curve {
                moment.at -= spared;
            }
        }
        self.total = self.steps.values().map(|s| s.end).fold(0.0, f64::max);
    }

    /// Déroulement supposé d'un premier chargement.
    fn first() -> Self {
        let mut out = Self::default();
        for (id, seconds) in FIRST {
            // Les shaders se compilent pendant que les modèles se lisent.
            let start = match id {
                steps::SHADERS => out.steps.get(steps::MODELS).map_or(0.0, |m| m.start),
                _ => out.total,
            };
            let step = StepTiming {
                start,
                end: start + seconds,
                ..StepTiming::default()
            };
            out.total = out.total.max(step.end);
            out.steps.insert(id.to_owned(), step);
        }
        out
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    /// Rang d'enregistrement : le plus ancien part le premier.
    saved: u64,
    timeline: Timeline,
}

/// Durées gardées, par chargement.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Timings {
    version: u32,
    entries: BTreeMap<String, Entry>,
}

impl Default for Timings {
    fn default() -> Self {
        Self {
            version: VERSION,
            entries: BTreeMap::new(),
        }
    }
}

impl Timings {
    /// Lit les durées gardées ; un fichier absent, abîmé ou plus récent repart de zéro.
    #[must_use]
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    /// Durées écrites en JSON (navigateur : mémoire du site) ; `None` si elles sont abîmées ou
    /// plus récentes.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        serde_json::from_str::<Self>(text)
            .ok()
            .filter(|t| t.version == VERSION && t.entries.values().all(|e| e.timeline.is_sound()))
    }

    /// Enregistre les durées.
    ///
    /// # Errors
    /// Dossier impossible à créer ou à écrire.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let new = path.with_extension("json.tmp");
        std::fs::write(&new, serde_json::to_vec(self)?)?;
        std::fs::rename(new, path)
    }

    /// Garde le déroulement de `key`.
    pub fn record(&mut self, key: &str, timeline: Timeline) {
        if !timeline.is_sound() || timeline.total <= 0.0 {
            return;
        }
        let saved = self.entries.values().map(|e| e.saved + 1).max();
        let entry = Entry {
            saved: saved.unwrap_or(0),
            timeline,
        };
        self.entries.insert(key.to_owned(), entry);
        while self.entries.len() > MOST {
            let oldest = self.entries.iter().min_by_key(|(_, e)| e.saved);
            let Some(oldest) = oldest.map(|(key, _)| key.clone()) else {
                break;
            };
            self.entries.remove(&oldest);
        }
    }

    /// Dernier déroulement mesuré de `key`.
    #[must_use]
    pub fn last(&self, key: &str) -> Option<&Timeline> {
        self.entries.get(key).map(|e| &e.timeline)
    }

    /// Déroulement attendu de `key` : le précédent, sinon la moyenne des chargements du même
    /// genre (même début, avant « : »), sinon une estimation.
    #[must_use]
    pub fn guide(&self, key: &str) -> Timeline {
        if let Some(last) = self.last(key) {
            return last.clone();
        }
        let kind = key.split(':').next();
        let alike: Vec<&Timeline> = self
            .entries
            .iter()
            .filter(|(k, _)| k.split(':').next() == kind)
            .map(|(_, e)| &e.timeline)
            .collect();
        if alike.is_empty() {
            return Timeline::first();
        }
        let mean = |values: Vec<f64>| values.iter().sum::<f64>() / values.len().max(1) as f64;
        let mut out = Timeline {
            total: mean(alike.iter().map(|t| t.total).collect()),
            steps: BTreeMap::new(),
        };
        let ids = alike.iter().flat_map(|t| t.steps.keys());
        for id in ids.collect::<std::collections::BTreeSet<_>>() {
            let known: Vec<_> = alike.iter().filter_map(|t| t.steps.get(id)).collect();
            let step = StepTiming {
                start: mean(known.iter().map(|s| s.start).collect()),
                end: mean(known.iter().map(|s| s.end).collect()),
                ..StepTiming::default()
            };
            out.steps.insert(id.clone(), step);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(total: f64) -> Timeline {
        let step = StepTiming {
            end: total,
            ..StepTiming::default()
        };
        Timeline {
            total,
            steps: BTreeMap::from([(steps::MODELS.to_owned(), step)]),
        }
    }

    #[test]
    fn durations_survive_a_restart_and_a_broken_file_starts_over() {
        let dir = std::env::temp_dir().join(format!("se_loading_{}", std::process::id()));
        let path = dir.join("x").join(TIMINGS_FILE);
        let mut timings = Timings::default();
        timings.record("launch:a", one(3.0));
        timings.save(&path).unwrap();
        assert_eq!(Timings::load(&path).guide("launch:a"), one(3.0));
        std::fs::write(&path, "{ abîmé").unwrap();
        assert!(Timings::load(&path).last("launch:a").is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_new_scene_expects_the_mean_of_the_others() {
        let mut timings = Timings::default();
        timings.record("scene:a", one(2.0));
        timings.record("scene:b", one(4.0));
        timings.record("launch:a", one(40.0));
        assert_eq!(timings.guide("scene:c").total, 3.0);
        assert_eq!(timings.guide("online:x"), Timeline::first());
    }

    #[test]
    fn only_the_latest_loadings_are_kept() {
        let mut timings = Timings::default();
        for i in 0..200 {
            timings.record(&format!("scene:{i}"), one(1.0));
        }
        assert_eq!(timings.entries.len(), MOST);
        assert!(timings.last("scene:199").is_some() && timings.last("scene:0").is_none());
    }
}
