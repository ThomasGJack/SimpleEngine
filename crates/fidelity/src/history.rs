//! Écarts et coûts d'une version à l'autre.
//!
//! Un fichier par machine : un temps ne se compare que sur la même machine, et deux cartes
//! graphiques n'arrondissent pas pareil. Une ligne rouge n'y entre pas : la dernière bonne
//! valeur reste, donc l'alerte aussi, jusqu'à la correction ou à [`History::accept`].

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::board::{Report, Status};
use crate::error::FidelityError;

/// Version du format.
pub const HISTORY_VERSION: u32 = 1;
/// Hausse qui alerte, en part de la tolérance.
pub const WORSE: f64 = 0.25;
/// Versions gardées par ligne.
const KEPT: usize = 20;

/// Une mesure passée.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Version mesurée : commit, ou version du moteur.
    pub version: String,
    /// Valeur mesurée.
    pub measured: f64,
    /// Part de la tolérance employée.
    pub used: f64,
    /// Coût (ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<f64>,
}

/// Évolution d'une ligne.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Change {
    /// Version comparée : la plus juste de celles gardées.
    pub version: String,
    /// Valeur mesurée alors.
    pub measured: f64,
    /// Part de la tolérance employée alors.
    pub used: f64,
    /// Coût alors (ms).
    pub ms: Option<f64>,
    /// Commits depuis, dans le code mesuré : cause probable d'une ligne rouge.
    pub commits: Vec<String>,
}

/// Historique d'une machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct History {
    /// Version du format.
    pub version: u32,
    /// Machine.
    pub machine: String,
    /// Mesures passées par ligne, de la plus ancienne à la plus récente.
    pub lines: BTreeMap<String, Vec<Entry>>,
}

impl History {
    /// Historique vide.
    #[must_use]
    pub fn new(machine: &str) -> Self {
        Self {
            version: HISTORY_VERSION,
            machine: machine.to_owned(),
            lines: BTreeMap::new(),
        }
    }

    /// Lit `path`, ou rend un historique vide s'il n'existe pas.
    ///
    /// # Errors
    /// Fichier illisible ou d'une autre version.
    pub fn load(path: &Path, machine: &str) -> Result<Self, FidelityError> {
        let wrong = |reason: String| FidelityError::File {
            path: path.display().to_string(),
            reason,
        };
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::new(machine)),
            Err(e) => return Err(wrong(e.to_string())),
        };
        let history: Self = serde_json::from_str(&text).map_err(|e| wrong(e.to_string()))?;
        if history.version != HISTORY_VERSION {
            return Err(wrong(format!(
                "version {} ; version lue par ce moteur : {HISTORY_VERSION}",
                history.version
            )));
        }
        Ok(history)
    }

    /// Écrit `path` (dossier créé au besoin).
    ///
    /// # Errors
    /// Écriture impossible.
    pub fn save(&self, path: &Path) -> Result<(), FidelityError> {
        let wrong = |reason: String| FidelityError::File {
            path: path.display().to_string(),
            reason,
        };
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| wrong(e.to_string()))?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| wrong(e.to_string()))?;
        se_core::fs::write_atomic(path, text + "\n").map_err(|e| wrong(e.to_string()))
    }

    /// Ajoute à chaque ligne mesurée son évolution, et passe au rouge celle dont l'écart a
    /// nettement grandi. `commits` donne les commits qui touchent des dossiers depuis une
    /// version ; vide si on ne sait pas.
    pub fn compare(
        &self,
        report: &mut Report,
        mut commits: impl FnMut(&str, &[String]) -> Vec<String>,
    ) {
        for subject in &mut report.subjects {
            for row in &mut subject.rows {
                let (Some(used), Some(past)) = (row.used, self.lines.get(&row.id)) else {
                    continue;
                };
                // La plus juste, et non la dernière : une dérive lente finit par se voir.
                let Some(best) = past.iter().rev().min_by(|a, b| a.used.total_cmp(&b.used)) else {
                    continue;
                };
                if matches!(row.status, Status::Within | Status::Followed)
                    && !row.noisy
                    && used > best.used + WORSE
                {
                    row.status = Status::Worse;
                }
                row.change = Some(Change {
                    version: best.version.clone(),
                    measured: best.measured,
                    used: best.used,
                    ms: past.last().and_then(|e| e.ms),
                    commits: if row.status.red() {
                        commits(&best.version, &row.sources)
                    } else {
                        Vec::new()
                    },
                });
            }
            subject.conclude();
        }
    }

    /// Garde les lignes justes de `report`, mesurées sur `version`. Un défaut simulé ne
    /// s'enregistre pas.
    pub fn record(&mut self, report: &Report, version: &str) {
        if report.defect.is_some() {
            return;
        }
        for row in report
            .rows()
            .filter(|r| matches!(r.status, Status::Within | Status::Followed))
        {
            let (Some(measured), Some(used)) = (row.measured, row.used) else {
                continue;
            };
            let past = self.lines.entry(row.id.clone()).or_default();
            past.retain(|e| e.version != version);
            past.push(Entry {
                version: version.to_owned(),
                measured,
                used,
                ms: row.cost.map(|c| c.ms),
            });
            let extra = past.len().saturating_sub(KEPT);
            past.drain(..extra);
        }
    }

    /// Accepte l'écart d'aujourd'hui de la ligne `id` : son passé est oublié. La raison
    /// s'écrit dans `docs/decisions.md`. `false` si la ligne n'a pas de passé.
    pub fn accept(&mut self, id: &str) -> bool {
        self.lines.remove(id).is_some()
    }
}
