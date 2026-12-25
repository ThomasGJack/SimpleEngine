//! Phase 102 : budget des scripts par tick, et rapport de temps par script.
//!
//! Chaque appel de script (`on_start`, `on_tick`) est chronométré. Le rapport donne, par
//! fichier, le nombre d'appels, le temps du dernier tick, la moyenne glissante, le pire
//! appel et le nombre de ticks où le script a dépassé son budget. Les mesures ne changent
//! jamais la logique du jeu : un script trop lent n'est pas sauté (le résultat resterait
//! déterministe), il est signalé dans la console et dans le rapport. Seule la limite dure
//! ([`crate::DEFAULT_TICK_BUDGET`], boucle infinie) interrompt un appel.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::Serialize;

/// Budget par défaut d'un fichier de script pendant un tick (toutes ses entités).
pub const DEFAULT_SCRIPT_BUDGET: Duration = Duration::from_millis(2);
/// Budget par défaut de tous les scripts pendant un tick (10 % d'un tick à 20 Hz).
pub const DEFAULT_SCRIPTS_TICK_BUDGET: Duration = Duration::from_millis(5);
/// Facteur appliqué aux budgets par défaut dans une compilation de debug, 50 fois plus
/// lente : les avertissements « script lent » n'y auraient aucun sens (et rempliraient la
/// console de l'éditeur et les journaux des tests).
const DEBUG_SLOWDOWN: u32 = if cfg!(debug_assertions) { 50 } else { 1 };
/// Ticks de suite au-dessus du budget avant d'avertir : un seul tick long vient presque toujours
/// d'un ordinateur occupé ailleurs, pas du script.
const SLOW_TICKS: u32 = 3;
/// Poids du dernier tick dans la moyenne glissante.
const EMA: f64 = 0.1;

/// Budgets de temps des scripts (mesure seulement).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ScriptBudget {
    /// Budget d'un fichier de script par tick (somme de ses appels).
    pub per_script: Duration,
    /// Budget de tous les scripts par tick.
    pub per_tick: Duration,
}

/// Budgets par défaut (multipliés par 50 dans une compilation de debug).
impl Default for ScriptBudget {
    fn default() -> Self {
        Self {
            per_script: DEFAULT_SCRIPT_BUDGET * DEBUG_SLOWDOWN,
            per_tick: DEFAULT_SCRIPTS_TICK_BUDGET * DEBUG_SLOWDOWN,
        }
    }
}

/// Mesures d'un fichier de script.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ScriptTiming {
    /// Fichier.
    pub script: String,
    /// Appels au dernier tick où il a tourné.
    pub calls: u32,
    /// Temps du dernier tick (µs).
    pub last_us: f64,
    /// Moyenne glissante par tick (µs).
    pub avg_us: f64,
    /// Appel le plus long depuis le début (µs).
    pub max_call_us: f64,
    /// Ticks où le fichier a dépassé son budget.
    pub over_budget: u64,
}

/// Rapport des scripts (outil MCP `script_budget`, éditeur, banc).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ScriptReport {
    /// Ticks mesurés.
    pub ticks: u64,
    /// Appels au dernier tick.
    pub calls: u32,
    /// Temps de tous les scripts au dernier tick (µs).
    pub last_tick_us: f64,
    /// Moyenne glissante par tick (µs).
    pub avg_tick_us: f64,
    /// Pire tick (µs).
    pub max_tick_us: f64,
    /// Ticks au-dessus du budget global.
    pub over_budget_ticks: u64,
    /// Budget d'un fichier (µs).
    pub budget_script_us: f64,
    /// Budget global (µs).
    pub budget_tick_us: f64,
    /// Compilation native de Luau active.
    pub native: bool,
    /// Fichiers, du plus coûteux au moins coûteux (moyenne).
    pub scripts: Vec<ScriptTiming>,
}

#[derive(Debug, Default)]
struct Entry {
    timing: ScriptTiming,
    tick_calls: u32,
    tick_time: Duration,
    ran: bool,
    /// Ticks de suite au-dessus du budget.
    slow_ticks: u32,
}

/// Chronomètre des scripts, tenu par l'hôte.
#[derive(Debug, Default)]
pub struct ScriptProfiler {
    budget: ScriptBudget,
    scripts: BTreeMap<String, Entry>,
    ticks: u64,
    calls: u32,
    last_tick: Duration,
    avg_tick_us: f64,
    max_tick_us: f64,
    over_budget_ticks: u64,
}

fn us(d: Duration) -> f64 {
    d.as_secs_f64() * 1e6
}

impl ScriptProfiler {
    /// Budgets.
    #[must_use]
    pub fn budget(&self) -> ScriptBudget {
        self.budget
    }

    /// Change les budgets.
    pub fn set_budget(&mut self, budget: ScriptBudget) {
        self.budget = budget;
    }

    /// Note un appel du tick en cours.
    pub fn record(&mut self, script: &str, elapsed: Duration) {
        let entry = match self.scripts.get_mut(script) {
            Some(e) => e,
            None => self
                .scripts
                .entry(script.to_owned())
                .or_insert_with(|| Entry {
                    timing: ScriptTiming {
                        script: script.to_owned(),
                        ..ScriptTiming::default()
                    },
                    ..Entry::default()
                }),
        };
        entry.tick_calls += 1;
        entry.tick_time += elapsed;
        entry.ran = true;
        entry.timing.max_call_us = entry.timing.max_call_us.max(us(elapsed));
    }

    /// Clôt le tick : moyennes, dépassements. Renvoie les fichiers qui dépassent
    /// leur budget depuis [`SLOW_TICKS`] ticks (un avertissement par série de dépassements).
    pub fn end_tick(&mut self) -> Vec<(String, f64)> {
        let mut total = Duration::ZERO;
        let mut calls = 0;
        let mut newly_over = Vec::new();
        for (name, e) in &mut self.scripts {
            if !e.ran {
                continue;
            }
            total += e.tick_time;
            calls += e.tick_calls;
            let t = &mut e.timing;
            t.calls = e.tick_calls;
            t.last_us = us(e.tick_time);
            t.avg_us = if t.avg_us == 0.0 {
                t.last_us
            } else {
                t.avg_us + (t.last_us - t.avg_us) * EMA
            };
            if e.tick_time > self.budget.per_script {
                t.over_budget += 1;
                e.slow_ticks = e.slow_ticks.saturating_add(1);
                if e.slow_ticks == SLOW_TICKS {
                    newly_over.push((name.clone(), t.last_us));
                }
            } else {
                e.slow_ticks = 0;
            }
            e.tick_calls = 0;
            e.tick_time = Duration::ZERO;
            e.ran = false;
        }
        if calls == 0 {
            return newly_over;
        }
        self.ticks += 1;
        self.calls = calls;
        self.last_tick = total;
        let last = us(total);
        self.avg_tick_us = if self.ticks == 1 {
            last
        } else {
            self.avg_tick_us + (last - self.avg_tick_us) * EMA
        };
        self.max_tick_us = self.max_tick_us.max(last);
        if total > self.budget.per_tick {
            self.over_budget_ticks += 1;
        }
        newly_over
    }

    /// Temps des scripts au dernier tick (ms).
    #[must_use]
    pub fn last_tick_ms(&self) -> f32 {
        self.last_tick.as_secs_f32() * 1000.0
    }

    /// Oublie un fichier (déchargé).
    pub fn forget(&mut self, script: &str) {
        self.scripts.remove(script);
    }

    /// Remet les compteurs à zéro (garde les budgets).
    pub fn reset(&mut self) {
        *self = Self {
            budget: self.budget,
            ..Self::default()
        };
    }

    /// Rapport complet.
    #[must_use]
    pub fn report(&self, native: bool) -> ScriptReport {
        let mut scripts: Vec<ScriptTiming> =
            self.scripts.values().map(|e| e.timing.clone()).collect();
        scripts.sort_by(|a, b| b.avg_us.total_cmp(&a.avg_us).then(a.script.cmp(&b.script)));
        ScriptReport {
            ticks: self.ticks,
            calls: self.calls,
            last_tick_us: us(self.last_tick),
            avg_tick_us: self.avg_tick_us,
            max_tick_us: self.max_tick_us,
            over_budget_ticks: self.over_budget_ticks,
            budget_script_us: us(self.budget.per_script),
            budget_tick_us: us(self.budget.per_tick),
            native,
            scripts,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_sums_calls_and_flags_over_budget_once() {
        let mut p = ScriptProfiler::default();
        p.set_budget(ScriptBudget {
            per_script: Duration::from_micros(100),
            per_tick: Duration::from_micros(150),
        });
        for tick in 1..=5 {
            p.record("a.luau", Duration::from_micros(40));
            p.record("a.luau", Duration::from_micros(80));
            p.record("b.luau", Duration::from_micros(10));
            let over = p.end_tick();
            // Averti une seule fois par série de dépassements.
            assert_eq!(over.len(), usize::from(tick == 3));
        }
        let r = p.report(false);
        assert_eq!(r.ticks, 5);
        assert_eq!(r.calls, 3);
        assert_eq!(r.scripts[0].script, "a.luau");
        assert_eq!(r.scripts[0].calls, 2);
        assert_eq!(r.scripts[0].over_budget, 5);
        assert_eq!(r.scripts[1].over_budget, 0);
        assert_eq!(r.over_budget_ticks, 0, "130 µs < 150 µs");
        assert!((r.last_tick_us - 130.0).abs() < 1e-6);
        assert!((r.scripts[0].max_call_us - 80.0).abs() < 1e-6);
    }

    #[test]
    fn a_single_long_tick_is_counted_but_not_reported() {
        let mut p = ScriptProfiler::default();
        p.set_budget(ScriptBudget {
            per_script: Duration::from_micros(100),
            per_tick: Duration::from_micros(150),
        });
        for micros in [900, 10, 900, 900, 10] {
            p.record("a.luau", Duration::from_micros(micros));
            assert!(p.end_tick().is_empty());
        }
        assert_eq!(p.report(false).scripts[0].over_budget, 3);
    }
}
