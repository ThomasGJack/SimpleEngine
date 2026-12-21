//! Références de performance `.seperf` et détection des régressions.
//!
//! Une référence garde, par métrique (« tick », « frame », « rendu », « gpu »…), la
//! moyenne, le 95ᵉ centile et le maximum en millisecondes. [`PerfReport::compare`]
//! compare une nouvelle mesure à la référence : une métrique régresse si sa moyenne
//! augmente de plus du seuil (en %) **et** d'au moins [`MIN_ABSOLUTE_MS`] (évite les
//! fausses alertes sur des portées de quelques microsecondes).

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::DebugError;
use crate::profiler::percentile;

/// Version du format `.seperf`.
pub const PERF_VERSION: u32 = 1;
/// Extension des références de performance.
pub const PERF_EXTENSION: &str = "seperf";
/// Hausse minimale (ms) pour parler de régression.
pub const MIN_ABSOLUTE_MS: f64 = 0.05;
/// Seuil par défaut (%).
pub const DEFAULT_THRESHOLD_PCT: f64 = 15.0;

/// Une métrique mesurée.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PerfMetric {
    /// Nombre de mesures.
    pub samples: usize,
    /// Moyenne (ms).
    pub mean_ms: f64,
    /// 95ᵉ centile (ms).
    pub p95_ms: f64,
    /// Maximum (ms).
    pub max_ms: f64,
}

impl PerfMetric {
    /// Statistiques d'une liste de durées (ms). `None` si la liste est vide.
    #[must_use]
    pub fn from_samples(values: &[f64]) -> Option<Self> {
        if values.is_empty() {
            return None;
        }
        let mut sorted = values.to_vec();
        sorted.sort_by(f64::total_cmp);
        #[allow(clippy::cast_precision_loss)]
        let mean = sorted.iter().sum::<f64>() / sorted.len() as f64;
        Some(Self {
            samples: sorted.len(),
            mean_ms: mean,
            p95_ms: percentile(&sorted, 0.95),
            max_ms: sorted.last().copied().unwrap_or(0.0),
        })
    }
}

/// Référence de performance (fichier `.seperf`, JSON).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PerfBaseline {
    /// Version du format ([`PERF_VERSION`]).
    pub version: u32,
    /// Nom de la référence.
    pub name: String,
    /// Date (secondes Unix).
    pub created_unix: u64,
    /// Machine de mesure (« linux x86_64 ») : comparer sur la même machine.
    pub machine: String,
    /// Métriques par nom.
    pub metrics: BTreeMap<String, PerfMetric>,
}

impl PerfBaseline {
    /// Référence à partir de durées (ms) par métrique.
    #[must_use]
    pub fn from_samples(name: &str, samples: &BTreeMap<String, Vec<f64>>) -> Self {
        Self {
            version: PERF_VERSION,
            name: name.to_owned(),
            created_unix: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            machine: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
            metrics: samples
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), PerfMetric::from_samples(v)?)))
                .collect(),
        }
    }

    /// Lit un fichier `.seperf`.
    ///
    /// # Errors
    /// Fichier absent, JSON invalide ou mauvaise version.
    pub fn load(path: &Path) -> Result<Self, DebugError> {
        let text = std::fs::read_to_string(path).map_err(|e| DebugError::io(path, &e))?;
        let baseline: Self = serde_json::from_str(&text).map_err(|e| DebugError::json(path, &e))?;
        if baseline.version != PERF_VERSION {
            return Err(DebugError::Version {
                path: path.display().to_string(),
                found: baseline.version,
                expected: PERF_VERSION,
            });
        }
        Ok(baseline)
    }

    /// Écrit le fichier `.seperf` (dossiers créés au besoin).
    ///
    /// # Errors
    /// Écriture impossible.
    pub fn save(&self, path: &Path) -> Result<(), DebugError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| DebugError::io(parent, &e))?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| DebugError::json(path, &e))?;
        std::fs::write(path, text + "\n").map_err(|e| DebugError::io(path, &e))
    }
}

/// Comparaison d'une métrique.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PerfComparison {
    /// Nom de la métrique.
    pub metric: String,
    /// Moyenne de référence (ms).
    pub baseline_ms: f64,
    /// Moyenne mesurée (ms).
    pub current_ms: f64,
    /// Variation en %.
    pub change_pct: f64,
    /// « régression », « amélioration » ou « stable ».
    pub status: &'static str,
}

/// Rapport de comparaison.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PerfReport {
    /// Nom de la référence.
    pub baseline: String,
    /// Seuil utilisé (%).
    pub threshold_pct: f64,
    /// `true` si aucune régression.
    pub passed: bool,
    /// Détail par métrique commune.
    pub comparisons: Vec<PerfComparison>,
    /// Métriques de la référence absentes de la mesure.
    pub missing: Vec<String>,
}

impl PerfReport {
    /// Compare `current` à `baseline` avec un seuil en %.
    #[must_use]
    pub fn compare(baseline: &PerfBaseline, current: &PerfBaseline, threshold_pct: f64) -> Self {
        let mut comparisons = Vec::new();
        let mut missing = Vec::new();
        for (name, base) in &baseline.metrics {
            let Some(cur) = current.metrics.get(name) else {
                missing.push(name.clone());
                continue;
            };
            let change_pct = if base.mean_ms > 0.0 {
                (cur.mean_ms - base.mean_ms) / base.mean_ms * 100.0
            } else {
                0.0
            };
            let delta = cur.mean_ms - base.mean_ms;
            let status = if change_pct > threshold_pct && delta >= MIN_ABSOLUTE_MS {
                "régression"
            } else if change_pct < -threshold_pct && -delta >= MIN_ABSOLUTE_MS {
                "amélioration"
            } else {
                "stable"
            };
            comparisons.push(PerfComparison {
                metric: name.clone(),
                baseline_ms: base.mean_ms,
                current_ms: cur.mean_ms,
                change_pct,
                status,
            });
        }
        let passed = comparisons.iter().all(|c| c.status != "régression");
        Self {
            baseline: baseline.name.clone(),
            threshold_pct,
            passed,
            comparisons,
            missing,
        }
    }

    /// Phrase lisible (« aucune régression » ou liste des métriques qui régressent).
    #[must_use]
    pub fn summary(&self) -> String {
        let regressions: Vec<String> = self
            .comparisons
            .iter()
            .filter(|c| c.status == "régression")
            .map(|c| {
                format!(
                    "{} : {:.3} ms → {:.3} ms ({:+.1} %, seuil {} %)",
                    c.metric, c.baseline_ms, c.current_ms, c.change_pct, self.threshold_pct
                )
            })
            .collect();
        let mut text = if regressions.is_empty() {
            format!(
                "aucune régression par rapport à « {} » ({} métrique(s), seuil {} %)",
                self.baseline,
                self.comparisons.len(),
                self.threshold_pct
            )
        } else {
            format!(
                "RÉGRESSION par rapport à « {} » : {}",
                self.baseline,
                regressions.join(" ; ")
            )
        };
        if !self.missing.is_empty() {
            text.push_str(&format!(
                " ; métriques absentes de la mesure : {}",
                self.missing.join(", ")
            ));
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(tick: f64, render: f64) -> BTreeMap<String, Vec<f64>> {
        BTreeMap::from([
            ("tick".to_owned(), vec![tick; 50]),
            ("rendu".to_owned(), vec![render; 50]),
        ])
    }

    #[test]
    fn artificial_regression_is_detected() {
        let base = PerfBaseline::from_samples("ref", &samples(2.0, 4.0));
        let same = PerfBaseline::from_samples("now", &samples(2.1, 3.9));
        assert!(PerfReport::compare(&base, &same, 15.0).passed);
        let slow = PerfBaseline::from_samples("now", &samples(3.0, 4.0));
        let report = PerfReport::compare(&base, &slow, 15.0);
        assert!(!report.passed);
        let s = report.summary();
        assert!(
            s.contains("RÉGRESSION") && s.contains("tick") && s.contains("+50.0 %"),
            "{s}"
        );
        let fast = PerfBaseline::from_samples("now", &samples(1.0, 4.0));
        let r = PerfReport::compare(&base, &fast, 15.0);
        assert!(r.passed);
        assert_eq!(r.comparisons[1].status, "amélioration");
    }

    #[test]
    fn tiny_scopes_do_not_alert() {
        let base = PerfBaseline::from_samples("ref", &samples(0.01, 4.0));
        let cur = PerfBaseline::from_samples("now", &samples(0.03, 4.0)); // +200 % mais 0,02 ms
        assert!(PerfReport::compare(&base, &cur, 15.0).passed);
    }

    #[test]
    fn file_round_trip_and_version() {
        let dir = std::env::temp_dir().join(format!("se_perf_{}", std::process::id()));
        let path = dir.join("ref.seperf");
        let base = PerfBaseline::from_samples("ref", &samples(2.0, 4.0));
        base.save(&path).unwrap();
        assert_eq!(PerfBaseline::load(&path).unwrap(), base);
        let text = std::fs::read_to_string(&path)
            .unwrap()
            .replace("\"version\": 1", "\"version\": 9");
        std::fs::write(&path, text).unwrap();
        let e = PerfBaseline::load(&path).unwrap_err().to_string();
        assert!(e.contains("version 9"), "{e}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
