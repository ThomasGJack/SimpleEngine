//! Phase 87 : mode sans échec et bissection.
//!
//! - [`CrashGuard`] : un témoin est écrit au lancement avec des mods et effacé à la sortie
//!   normale ; s'il est encore là au lancement suivant, le jeu a planté avec ces mods et se
//!   lance une fois en mode sans échec (sans mods).
//! - [`bisect`] : relance avec la moitié des mods (dépendances comprises) jusqu'à trouver
//!   celui qui fait planter.

use std::path::{Path, PathBuf};

use crate::order::LoadOrder;

/// Témoin de lancement avec des mods.
#[derive(Debug, Clone)]
pub struct CrashGuard {
    path: PathBuf,
}

/// Fichier témoin dans le cache des mods.
pub const CRASH_MARKER: &str = "lancement-en-cours.txt";

impl CrashGuard {
    /// Témoin dans `cache`.
    #[must_use]
    pub fn new(cache: &Path) -> Self {
        Self {
            path: cache.join(CRASH_MARKER),
        }
    }

    /// Mods actifs lors d'un lancement précédent qui ne s'est pas terminé normalement
    /// (le témoin est effacé : le mode sans échec ne dure qu'un lancement).
    #[must_use]
    pub fn previous_crash(&self) -> Option<Vec<String>> {
        let text = std::fs::read_to_string(&self.path).ok()?;
        let _ = std::fs::remove_file(&self.path);
        Some(text.lines().map(str::to_owned).collect())
    }

    /// Note le début d'un lancement avec `mods`.
    pub fn begin(&self, mods: &[String]) {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&self.path, mods.join("\n"));
    }

    /// Sortie normale : efface le témoin.
    pub fn end(&self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Ajoute à `set` toutes les dépendances de ses mods (ordre de chargement conservé).
fn with_dependencies(set: &[String], order: &LoadOrder) -> Vec<String> {
    order
        .ids
        .iter()
        .filter(|id| set.contains(id) || set.iter().any(|s| order.depends_on(s, id)))
        .cloned()
        .collect()
}

/// Bissection : `crashes(mods)` lance le jeu avec ces mods et dit s'il plante. Renvoie le
/// mod fautif (`None` si aucun sous-ensemble ne plante) et le nombre de lancements.
pub fn bisect<F: FnMut(&[String]) -> bool>(
    order: &LoadOrder,
    mut crashes: F,
) -> (Option<String>, usize) {
    let mut runs = 0;
    let mut candidates = order.ids.clone();
    runs += 1;
    if !crashes(&candidates) {
        return (None, runs);
    }
    while candidates.len() > 1 {
        let half: Vec<String> = candidates[..candidates.len() / 2].to_vec();
        runs += 1;
        if crashes(&with_dependencies(&half, order)) {
            candidates = half;
        } else {
            candidates = candidates[candidates.len() / 2..].to_vec();
        }
    }
    (candidates.pop(), runs)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::manifest::ModManifest;
    use crate::order::load_order;

    #[test]
    fn finds_the_culprit_with_dependencies() {
        let mut ms: Vec<ModManifest> = (0..7)
            .map(|i| ModManifest::new(&format!("a.m{i}"), "m", "demo"))
            .collect();
        // m5 dépend de m0 : il ne plante qu'avec sa dépendance chargée.
        ms[5].dependencies.insert("a.m0".to_owned(), "*".to_owned());
        let order = load_order(&ms.iter().collect::<Vec<_>>()).unwrap();
        let (found, runs) = bisect(&order, |set| set.iter().any(|s| s == "a.m5"));
        assert_eq!(found.as_deref(), Some("a.m5"));
        assert!(runs <= 4, "{runs}");
        let (none, _) = bisect(&order, |_| false);
        assert!(none.is_none());
    }

    #[test]
    fn guard_detects_an_unfinished_launch() {
        let dir = std::env::temp_dir().join(format!("se_mods_guard_{}", std::process::id()));
        let g = CrashGuard::new(&dir);
        g.begin(&["a.b".to_owned()]);
        assert_eq!(g.previous_crash(), Some(vec!["a.b".to_owned()]));
        assert_eq!(g.previous_crash(), None);
        g.begin(&[]);
        g.end();
        assert_eq!(g.previous_crash(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
