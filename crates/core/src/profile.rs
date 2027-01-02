//! Profil CPU du tick logique (phase 98, Élan 1).
//!
//! Chaque appel à [`crate::Engine::add_fixed_systems`] forme une **étape** chronométrée à part
//! (nom = systèmes qu'elle contient). Le tick ajoute ses propres étapes internes
//! (`snapshot_previous_transforms`, `advance_environment`). La ressource [`TickProfile`] garde
//! le dernier tick et une fenêtre glissante de [`PROFILE_WINDOW`] ticks : moyenne, p95, max.
//!
//! Le profil ne change rien à la logique (même ordre, même résultat) ; mesurer coûte deux
//! lectures d'horloge par étape.

use std::collections::VecDeque;
use std::time::Duration;

use se_ecs::resource::Resource;
use serde::Serialize;

use crate::memory::AllocCounters;

/// Nombre de ticks gardés pour les moyennes et centiles (5 s à 20 Hz).
pub const PROFILE_WINDOW: usize = 100;

/// Mesures d'une étape du tick.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct StageStats {
    /// Nom lisible de l'étape (systèmes qu'elle contient, séparés par « + »).
    pub name: String,
    /// Durée au dernier tick, en millisecondes.
    pub last_ms: f64,
    /// Moyenne sur la fenêtre, en millisecondes.
    pub mean_ms: f64,
    /// 95e centile sur la fenêtre, en millisecondes.
    pub p95_ms: f64,
    /// Maximum sur la fenêtre, en millisecondes.
    pub max_ms: f64,
    /// Part du tick moyen (0..=1).
    pub share: f64,
    /// Allocations au dernier tick (phase 101 ; zéro sans sonde, voir
    /// [`crate::set_alloc_probe`]).
    pub allocs_last: u64,
    /// Octets alloués au dernier tick.
    pub alloc_bytes_last: u64,
    /// Allocations moyennes par tick sur la fenêtre.
    pub allocs_mean: f64,
}

/// Résumé du profil, prêt à sérialiser (MCP `get_tick_profile`, bancs).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct TickProfileReport {
    /// Ticks mesurés depuis le début.
    pub ticks: u64,
    /// Ticks dans la fenêtre glissante.
    pub window: usize,
    /// Budget d'un tick (durée du pas fixe), en millisecondes.
    pub budget_ms: f64,
    /// Tick complet : dernier, moyenne, p95, max (millisecondes).
    pub total: StageStats,
    /// Travail de l'ECS autour des systèmes, moyenne en millisecondes : choisir le suivant,
    /// évaluer les conditions, appliquer les commandes. Le parcours des objets, fondu dans chaque
    /// système par le compilateur, est compté dans les étapes.
    pub ecs_ms: f64,
    /// Part de `ecs_ms` dans le tick moyen (0..=1).
    pub ecs_share: f64,
    /// Étapes dans l'ordre d'exécution.
    pub stages: Vec<StageStats>,
}

/// Profil CPU du tick (ressource ECS tenue à jour par [`crate::Engine::tick`]).
#[derive(Resource, Debug, Clone, Default)]
pub struct TickProfile {
    names: Vec<String>,
    /// Une fenêtre par étape (microsecondes), même ordre que `names`.
    samples: Vec<VecDeque<u32>>,
    totals: VecDeque<u32>,
    /// Coût du lancement des systèmes (nanosecondes), un tick de temps en temps.
    launches: VecDeque<u64>,
    /// Allocations par étape (même ordre que `names`) puis tick complet (dernier élément).
    allocs: Vec<VecDeque<AllocCounters>>,
    ticks: u64,
    budget: Duration,
}

fn micros(d: Duration) -> u32 {
    u32::try_from(d.as_micros()).unwrap_or(u32::MAX)
}

fn push<T>(window: &mut VecDeque<T>, value: T) {
    if window.len() == PROFILE_WINDOW {
        window.pop_front();
    }
    window.push_back(value);
}

fn stats(name: &str, window: &VecDeque<u32>, mean_total: f64) -> StageStats {
    if window.is_empty() {
        return StageStats {
            name: name.to_owned(),
            ..StageStats::default()
        };
    }
    let mut sorted: Vec<u32> = window.iter().copied().collect();
    sorted.sort_unstable();
    let ms = |us: u32| f64::from(us) / 1000.0;
    let mean = sorted.iter().map(|&v| f64::from(v)).sum::<f64>() / sorted.len() as f64 / 1000.0;
    let p95_index = ((sorted.len() as f64) * 0.95).ceil() as usize;
    StageStats {
        name: name.to_owned(),
        last_ms: window.back().map_or(0.0, |&v| ms(v)),
        mean_ms: mean,
        p95_ms: ms(sorted[p95_index.clamp(1, sorted.len()) - 1]),
        max_ms: sorted.last().map_or(0.0, |&v| ms(v)),
        share: if mean_total > 0.0 {
            (mean / mean_total).min(1.0)
        } else {
            0.0
        },
        ..StageStats::default()
    }
}

fn with_allocs(stage: StageStats, window: Option<&VecDeque<AllocCounters>>) -> StageStats {
    let Some(window) = window.filter(|w| !w.is_empty()) else {
        return stage;
    };
    let last = window.back().copied().unwrap_or_default();
    StageStats {
        allocs_last: last.allocations,
        alloc_bytes_last: last.bytes,
        allocs_mean: window.iter().map(|a| a.allocations as f64).sum::<f64>() / window.len() as f64,
        ..stage
    }
}

fn longest(
    limit: usize,
    names: &[String],
    windows: &[VecDeque<u32>],
    micros: impl Fn(&VecDeque<u32>) -> f64,
) -> Vec<(String, f64)> {
    let mut all: Vec<(&String, f64)> = (names.iter())
        .zip(windows.iter().map(|w| micros(w) / 1000.0))
        .collect();
    all.sort_by(|a, b| b.1.total_cmp(&a.1));
    all.truncate(limit);
    all.into_iter().map(|(n, ms)| (n.clone(), ms)).collect()
}

impl TickProfile {
    /// Profil vide pour un pas fixe de `budget`.
    #[must_use]
    pub fn new(budget: Duration) -> Self {
        Self {
            budget,
            ..Self::default()
        }
    }

    /// Enregistre un tick : durée de chaque étape (`names` et `durations` dans le même ordre)
    /// et durée totale. Les étapes apparues depuis le tick précédent sont ajoutées.
    pub fn record(&mut self, names: &[String], durations: &[Duration], total: Duration) {
        self.record_with_allocs(names, durations, &[], total);
    }

    /// Comme [`Self::record`], avec les allocations de chaque étape (`allocs` : une entrée par
    /// étape, puis le tick complet ; vide si aucune sonde n'est branchée).
    pub fn record_with_allocs(
        &mut self,
        names: &[String],
        durations: &[Duration],
        allocs: &[AllocCounters],
        total: Duration,
    ) {
        if self.names.as_slice() != names {
            // Étapes ajoutées en cours de route (installations tardives) : on repart à zéro
            // pour ne pas mélanger des fenêtres d'étapes différentes.
            self.names = names.to_vec();
            self.samples = vec![VecDeque::with_capacity(PROFILE_WINDOW); names.len()];
            self.allocs = vec![VecDeque::with_capacity(PROFILE_WINDOW); names.len() + 1];
            self.totals.clear();
            self.launches.clear();
        }
        for (window, d) in self.samples.iter_mut().zip(durations) {
            push(window, micros(*d));
        }
        for (window, a) in self.allocs.iter_mut().zip(allocs) {
            push(window, *a);
        }
        push(&mut self.totals, micros(total));
        self.ticks += 1;
    }

    /// Note le temps passé par l'ECS autour des systèmes pendant le dernier tick.
    pub fn record_launch(&mut self, cost: Duration) {
        push(
            &mut self.launches,
            u64::try_from(cost.as_nanos()).unwrap_or(u64::MAX),
        );
    }

    /// Durée moyenne d'un tick sur la fenêtre (ms), sans calculer le rapport complet.
    #[must_use]
    pub fn mean_ms(&self) -> f64 {
        let sum: f64 = self.totals.iter().map(|us| f64::from(*us)).sum();
        sum / self.totals.len().max(1) as f64 / 1000.0
    }

    /// Étapes les plus longues en moyenne : nom, ms. Sans centiles ni tri des fenêtres : assez
    /// léger pour être lu pendant le jeu.
    #[must_use]
    pub fn heaviest(&self, limit: usize) -> Vec<(String, f64)> {
        longest(limit, &self.names, &self.samples, |w| {
            w.iter().map(|us| f64::from(*us)).sum::<f64>() / w.len().max(1) as f64
        })
    }

    /// Étapes les plus longues du dernier tick : nom, ms.
    #[must_use]
    pub fn heaviest_last(&self, limit: usize) -> Vec<(String, f64)> {
        longest(limit, &self.names, &self.samples, |w| {
            w.back().map_or(0.0, |us| f64::from(*us))
        })
    }

    /// Ticks mesurés depuis le début.
    #[must_use]
    pub fn ticks(&self) -> u64 {
        self.ticks
    }

    /// Résumé : tick complet et étapes (dans l'ordre d'exécution).
    #[must_use]
    pub fn report(&self) -> TickProfileReport {
        let total = stats("tick", &self.totals, 0.0);
        let mean_total = total.mean_ms;
        let total = with_allocs(
            StageStats {
                share: if self.totals.is_empty() { 0.0 } else { 1.0 },
                ..total
            },
            self.allocs.last(),
        );
        let launches: f64 = self.launches.iter().map(|ns| *ns as f64).sum();
        let ecs_ms = launches / self.launches.len().max(1) as f64 / 1e6;
        TickProfileReport {
            ecs_ms,
            ecs_share: if mean_total > 0.0 {
                (ecs_ms / mean_total).min(1.0)
            } else {
                0.0
            },
            ticks: self.ticks,
            window: self.totals.len(),
            budget_ms: self.budget.as_secs_f64() * 1000.0,
            stages: self
                .names
                .iter()
                .zip(&self.samples)
                .enumerate()
                .map(|(i, (name, window))| {
                    with_allocs(stats(name, window, mean_total), self.allocs.get(i))
                })
                .collect(),
            total,
        }
    }

    /// Étapes triées de la plus chère à la moins chère (moyenne), au plus `limit`.
    #[must_use]
    pub fn hottest(&self, limit: usize) -> Vec<StageStats> {
        let mut stages = self.report().stages;
        stages.sort_by(|a, b| b.mean_ms.total_cmp(&a.mean_ms));
        stages.truncate(limit);
        stages
    }
}

/// Nom court d'un système : `se_nav::agent::nav_step_agents` → `nav_step_agents`.
#[must_use]
pub fn short_system_name(full: &str) -> String {
    // Les génériques (`foo<bar::Baz>`) gardent leur contenu : on coupe avant le premier `<`.
    let head = full.split('<').next().unwrap_or(full);
    let short = head.rsplit("::").next().unwrap_or(head);
    if head.len() == full.len() {
        short.to_owned()
    } else {
        format!("{short}<…>")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_mean_p95_and_share() {
        let mut p = TickProfile::new(Duration::from_millis(50));
        let names = vec!["a".to_owned(), "b".to_owned()];
        for i in 0..200u64 {
            let a = Duration::from_micros(1000 + i % 10);
            let b = Duration::from_micros(3000);
            p.record(&names, &[a, b], a + b);
        }
        let r = p.report();
        assert_eq!(r.ticks, 200);
        assert_eq!(r.window, PROFILE_WINDOW);
        assert!((r.budget_ms - 50.0).abs() < 1e-9);
        assert!((r.stages[1].mean_ms - 3.0).abs() < 1e-9);
        assert!(
            (r.stages[0].p95_ms - 1.009).abs() < 1e-3,
            "{:?}",
            r.stages[0]
        );
        assert!((r.stages[1].share - 0.75).abs() < 0.01, "{:?}", r.stages[1]);
        assert_eq!(p.hottest(1)[0].name, "b");
        assert_eq!(p.heaviest(1), [("b".to_owned(), 3.0)]);
        assert_eq!(p.heaviest_last(2)[1].0, "a");
        assert_eq!(r.ecs_ms, 0.0);
        p.record_launch(Duration::from_micros(300));
        p.record_launch(Duration::from_micros(500));
        let r = p.report();
        assert!((r.ecs_ms - 0.4).abs() < 1e-9, "{}", r.ecs_ms);
        assert!((r.ecs_share - 0.1).abs() < 0.001, "{}", r.ecs_share);
    }

    #[test]
    fn new_stage_resets_windows() {
        let mut p = TickProfile::default();
        let one = vec!["a".to_owned()];
        p.record(&one, &[Duration::from_millis(1)], Duration::from_millis(1));
        let two = vec!["a".to_owned(), "b".to_owned()];
        p.record(
            &two,
            &[Duration::from_millis(1), Duration::from_millis(2)],
            Duration::from_millis(3),
        );
        let r = p.report();
        assert_eq!(r.window, 1);
        assert_eq!(r.stages.len(), 2);
        assert_eq!(r.ticks, 2);
    }

    #[test]
    fn short_names() {
        assert_eq!(
            short_system_name("se_nav::agent::nav_step_agents"),
            "nav_step_agents"
        );
        assert_eq!(short_system_name("run_scripts"), "run_scripts");
        assert_eq!(short_system_name("a::f<b::C>"), "f<…>");
    }
}
