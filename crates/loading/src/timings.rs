//! Durées des chargements précédents sur cette machine.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::progress::steps;

/// Fichier des durées, dans le dossier du joueur.
pub const TIMINGS_FILE: &str = "chargement.json";
const VERSION: u32 = 2;
/// Chargements gardés.
const MOST: usize = 64;

/// Durées d'un premier lancement (s), quand rien n'a encore été mesuré : les parts relevées sur une
/// RTX 5070 Ti dont le pilote compile tout.
const FIRST: [(&str, f64); 9] = [
    (steps::DOWNLOAD, 8.0),
    (steps::CONNECT, 0.5),
    (steps::SCENE, 0.3),
    (steps::ENGINE, 3.5),
    (steps::MODELS, 1.5),
    (steps::TEXTURES, 0.5),
    (steps::SOUNDS, 0.3),
    (steps::SHADERS, 12.0),
    (steps::PREPARE, 10.0),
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

    /// Secondes passées aux étapes que la carte graphique garde.
    fn kept_by_driver(&self) -> f64 {
        let steps = KEPT_BY_DRIVER.iter().filter_map(|id| self.steps.get(*id));
        steps.map(|s| s.end - s.start).sum()
    }

    /// Le même déroulement quand la carte graphique a gardé les shaders : le temps qu'ils sont
    /// seuls à prendre disparaît presque, et le moteur 3D comme les modèles vont plus vite aussi.
    fn once_kept(&self) -> Self {
        let kept = |id: &String| KEPT_BY_DRIVER.contains(&id.as_str());
        let mut edges: Vec<f64> = self.steps.values().flat_map(|s| [s.start, s.end]).collect();
        edges.push(self.total);
        edges.sort_unstable_by(f64::total_cmp);
        // Morceaux (début, début une fois rétréci, allure).
        let mut parts = vec![(0.0, 0.0, 1.0)];
        for pair in edges.windows(2).filter(|p| p[1] > p[0]) {
            let middle = f64::midpoint(pair[0], pair[1]);
            let mut busy = self
                .steps
                .iter()
                .filter(|(_, s)| s.start < middle && middle < s.end);
            let alone = busy.clone().next().is_some() && busy.clone().all(|(id, _)| kept(id));
            let slowed = |id: &String| kept(id) || id == steps::ENGINE || id == steps::MODELS;
            let pace = match alone {
                true => ONCE_KEPT,
                false if busy.clone().next().is_some() && busy.all(|(id, _)| slowed(id)) => LIGHTER,
                false => 1.0,
            };
            let (from, to, before) = parts[parts.len() - 1];
            let start = to + (pair[0] - from) * before;
            parts.push((pair[0], start, pace));
        }
        let moved = |at: f64| {
            let part = parts.iter().rev().find(|p| p.0 <= at).unwrap_or(&parts[0]);
            part.1 + (at - part.0) * part.2
        };
        let mut out = self.clone();
        out.total = moved(self.total);
        for step in out.steps.values_mut() {
            (step.start, step.end) = (moved(step.start), moved(step.end));
            for moment in &mut step.curve {
                moment.at = moved(moment.at);
            }
        }
        out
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

/// Ce qu'un chargement devrait durer.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Guide {
    /// Shaders gardés par le pilote.
    pub fast: Timeline,
    /// Shaders à recompiler, si c'est bien plus long.
    pub slow: Option<Timeline>,
    /// Le précédent lancement du même programme était rapide : celui-ci devrait l'être. Sinon,
    /// la barre attend de voir lequel des deux déroulements suivre.
    pub sure: bool,
    /// Rien n'a encore été mesuré : [`Self::fast`] suppose un jeu 3D.
    pub blind: bool,
}

impl From<Timeline> for Guide {
    fn from(fast: Timeline) -> Self {
        Self {
            fast,
            sure: true,
            ..Self::default()
        }
    }
}

/// Étapes que la carte graphique garde d'un lancement à l'autre : longues la première fois,
/// presque gratuites ensuite.
const KEPT_BY_DRIVER: [&str; 2] = [steps::SHADERS, steps::PREPARE];
/// Part de leur durée qui reste quand tout est gardé.
const ONCE_KEPT: f64 = 0.02;
/// Part de la durée du moteur 3D et des modèles, qui attendent le pilote pendant qu'il compile,
/// quand rien d'autre ne les accompagne.
const LIGHTER: f64 = 0.4;
/// En dessous (s), ces étapes ne distinguent pas un premier lancement d'un autre.
const LIGHT: f64 = 0.5;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct Entry {
    /// Rang d'enregistrement : le plus ancien part le premier.
    saved: u64,
    /// Version du jeu qui a mesuré : une autre recompile ses shaders.
    #[serde(default)]
    stamp: String,
    /// Chargements de suite qui ont compilé les shaders.
    #[serde(default)]
    colds: u32,
    /// Dernier chargement qui a compilé les shaders.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cold: Option<Timeline>,
    /// Dernier chargement qui les avait déjà.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    warm: Option<Timeline>,
}

impl Entry {
    /// Le dernier chargement mesuré.
    fn last(&self) -> Option<&Timeline> {
        if self.colds > 0 {
            self.cold.as_ref().or(self.warm.as_ref())
        } else {
            self.warm.as_ref().or(self.cold.as_ref())
        }
    }

    fn is_sound(&self) -> bool {
        let kept = || self.cold.iter().chain(&self.warm);
        kept().next().is_some() && kept().all(Timeline::is_sound)
    }

    /// Ce chargement a-t-il compilé ses shaders ?
    fn was_cold(&self, timeline: &Timeline) -> bool {
        let heavy = timeline.kept_by_driver();
        if heavy < LIGHT {
            return false;
        }
        let Some(cold) = self.cold.as_ref().map(Timeline::kept_by_driver) else {
            return true;
        };
        // Au plus proche des deux ; sans mesure rapide, à la moitié de la lente.
        let warm = self
            .warm
            .as_ref()
            .map_or(cold / 4.0, Timeline::kept_by_driver);
        heavy * heavy >= cold * warm.max(0.001)
    }

    fn guide(&self, stamp: &str) -> Option<Guide> {
        let fast = self
            .warm
            .clone()
            .or_else(|| self.cold.as_ref().map(Timeline::once_kept))?;
        let slow = self.cold.clone().filter(|c| c.total > fast.total);
        let sure = slow.is_none() || (self.stamp == stamp && self.colds == 0);
        Some(Guide {
            fast,
            slow,
            sure,
            blind: false,
        })
    }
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
            .filter(|t| t.version == VERSION && t.entries.values().all(Entry::is_sound))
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

    /// Garde le déroulement de `key`. `stamp` : version du jeu qui l'a mesuré.
    pub fn record(&mut self, key: &str, stamp: &str, timeline: Timeline) {
        if !timeline.is_sound() || timeline.total <= 0.0 {
            return;
        }
        let saved = self.entries.values().map(|e| e.saved + 1).max();
        let entry = self.entries.entry(key.to_owned()).or_default();
        if entry.was_cold(&timeline) {
            entry.colds = entry.colds.saturating_add(1);
            entry.cold = Some(timeline);
        } else {
            entry.colds = 0;
            entry.warm = Some(timeline);
        }
        entry.saved = saved.unwrap_or(0);
        stamp.clone_into(&mut entry.stamp);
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
        self.entries.get(key).and_then(Entry::last)
    }

    /// Déroulement attendu de `key` : le précédent, sinon la moyenne des chargements du même
    /// genre (même début, avant « : »), sinon une estimation. `stamp` : version du jeu.
    #[must_use]
    pub fn guide(&self, key: &str, stamp: &str) -> Guide {
        if let Some(guide) = self.entries.get(key).and_then(|e| e.guide(stamp)) {
            return guide;
        }
        let kind = key.split(':').next();
        let alike: Vec<&Timeline> = self
            .entries
            .iter()
            .filter(|(k, _)| k.split(':').next() == kind)
            .filter_map(|(_, e)| e.last())
            .collect();
        if alike.is_empty() {
            return Guide {
                blind: true,
                ..Timeline::first().into()
            };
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
        out.into()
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
        timings.record("launch:a", "v1", one(3.0));
        timings.save(&path).unwrap();
        assert_eq!(Timings::load(&path).guide("launch:a", "v1").fast, one(3.0));
        std::fs::write(&path, "{ abîmé").unwrap();
        assert!(Timings::load(&path).last("launch:a").is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_new_scene_expects_the_mean_of_the_others() {
        let mut timings = Timings::default();
        timings.record("scene:a", "v1", one(2.0));
        timings.record("scene:b", "v1", one(4.0));
        timings.record("launch:a", "v1", one(40.0));
        assert_eq!(timings.guide("scene:c", "v1").fast.total, 3.0);
        assert_eq!(timings.guide("online:x", "v1").fast, Timeline::first());
    }

    #[test]
    fn only_the_latest_loadings_are_kept() {
        let mut timings = Timings::default();
        for i in 0..200 {
            timings.record(&format!("scene:{i}"), "v1", one(1.0));
        }
        assert_eq!(timings.entries.len(), MOST);
        assert!(timings.last("scene:199").is_some() && timings.last("scene:0").is_none());
    }

    /// Moteur, modèles, shaders puis image de préparation, comme mesuré sur une RTX 5070 Ti.
    fn game(engine: f64, models: f64, shaders: f64, prepare: f64) -> Timeline {
        let step = |start: f64, end: f64| StepTiming {
            start,
            end,
            ..StepTiming::default()
        };
        let ready = engine + shaders.max(models);
        Timeline {
            total: ready + prepare,
            steps: BTreeMap::from([
                (steps::ENGINE.to_owned(), step(0.0, engine)),
                (steps::MODELS.to_owned(), step(engine, engine + models)),
                (steps::SHADERS.to_owned(), step(engine, engine + shaders)),
                (steps::PREPARE.to_owned(), step(ready, ready + prepare)),
            ]),
        }
    }

    #[test]
    fn a_first_launch_does_not_make_the_next_one_look_slow() {
        let mut timings = Timings::default();
        let (cold, warm) = (game(3.71, 1.61, 11.86, 10.05), game(2.04, 0.6, 0.59, 0.06));
        timings.record("launch:a", "v1", cold.clone());
        // Le deuxième lancement peut retrouver ses shaders : sa durée se devine, sans certitude.
        let next = timings.guide("launch:a", "v1");
        assert!((next.fast.total - warm.total).abs() < 0.7, "{next:?}");
        assert_eq!((next.slow, next.sure), (Some(cold.clone()), false));
        timings.record("launch:a", "v1", warm.clone());
        let both = |sure| Guide {
            fast: warm.clone(),
            slow: Some(cold.clone()),
            sure,
            ..Guide::default()
        };
        assert_eq!(timings.guide("launch:a", "v1"), both(true));
        // Un jeu mis à jour recompile peut-être, une machine qui vient de recompiler aussi.
        assert_eq!(timings.guide("launch:a", "v2"), both(false));
        timings.record("launch:a", "v1", cold.clone());
        assert_eq!(timings.guide("launch:a", "v1"), both(false));
        // Un autre programme qui retrouve ses shaders n'efface pas la durée d'une compilation.
        timings.record("launch:a", "v2", warm.clone());
        assert_eq!(timings.guide("launch:a", "v2"), both(true));
    }
}
