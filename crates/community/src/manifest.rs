//! Manifeste de version lu par le launcher (`launcher.json`, versionné).
//!
//! ```json
//! { "version": 1, "game": "SimpleDemo", "latest": "0.2.0", "minimum": "0.1.0",
//!   "notes": "Nouvelle boutique", "download": "steam://run/480" }
//! ```

use std::cmp::Ordering;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{CommunityError, check_version, format_err, load_json};

/// Version actuelle du manifeste du launcher.
pub const LAUNCHER_MANIFEST_VERSION: u32 = 1;
/// Nom de fichier conventionnel.
pub const LAUNCHER_MANIFEST_FILE: &str = "launcher.json";

/// Manifeste publié par l'équipe du jeu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LauncherManifest {
    /// Version du format ([`LAUNCHER_MANIFEST_VERSION`]).
    pub version: u32,
    /// Nom du jeu.
    #[serde(default)]
    pub game: String,
    /// Dernière version du jeu (« 0.2.0 »).
    pub latest: String,
    /// Version minimale encore acceptée par les serveurs.
    #[serde(default)]
    pub minimum: String,
    /// Notes de version.
    #[serde(default)]
    pub notes: String,
    /// Où mettre à jour (lien Steam).
    #[serde(default)]
    pub download: String,
}

impl Default for LauncherManifest {
    fn default() -> Self {
        Self {
            version: LAUNCHER_MANIFEST_VERSION,
            game: String::new(),
            latest: "0.0.0".into(),
            minimum: String::new(),
            notes: String::new(),
            download: String::new(),
        }
    }
}

/// Résultat de la vérification de version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionStatus {
    /// À jour.
    UpToDate,
    /// Mise à jour disponible mais facultative.
    UpdateAvailable,
    /// Trop ancien : jouer en ligne est refusé.
    UpdateRequired,
}

impl VersionStatus {
    /// Texte affiché.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::UpToDate => "À jour",
            Self::UpdateAvailable => "Mise à jour disponible",
            Self::UpdateRequired => "Mets à jour via Steam",
        }
    }
}

fn parse(version: &str) -> Vec<u64> {
    version
        .trim()
        .trim_start_matches('v')
        .split(['.', '-'])
        .map_while(|p| p.parse().ok())
        .collect()
}

/// Compare deux versions « a.b.c ».
#[must_use]
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let (a, b) = (parse(a), parse(b));
    let n = a.len().max(b.len());
    for i in 0..n {
        let o = a.get(i).unwrap_or(&0).cmp(b.get(i).unwrap_or(&0));
        if o != Ordering::Equal {
            return o;
        }
    }
    Ordering::Equal
}

impl LauncherManifest {
    /// Lit le manifeste (manifeste par défaut s'il n'existe pas).
    ///
    /// # Errors
    /// Fichier illisible ou invalide.
    pub fn load(path: &Path) -> Result<Self, CommunityError> {
        let m: Self = load_json(path)?;
        check_version(path, m.version, LAUNCHER_MANIFEST_VERSION)?;
        Ok(m)
    }

    /// Lit un manifeste depuis un texte JSON.
    ///
    /// # Errors
    /// JSON invalide ou version non gérée.
    pub fn from_json(text: &str, origin: &str) -> Result<Self, CommunityError> {
        let path = Path::new(origin);
        let m: Self = serde_json::from_str(text).map_err(|e| format_err(path, e))?;
        check_version(path, m.version, LAUNCHER_MANIFEST_VERSION)?;
        Ok(m)
    }

    /// État de la version `installed` par rapport au manifeste.
    #[must_use]
    pub fn check(&self, installed: &str) -> VersionStatus {
        if !self.minimum.is_empty() && compare_versions(installed, &self.minimum).is_lt() {
            VersionStatus::UpdateRequired
        } else if compare_versions(installed, &self.latest).is_lt() {
            VersionStatus::UpdateAvailable
        } else {
            VersionStatus::UpToDate
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(compare_versions("0.10.0", "0.9.1").is_gt());
        assert!(compare_versions("v1.0", "1.0.0").is_eq());
        let m = LauncherManifest {
            latest: "0.3.0".into(),
            minimum: "0.2.0".into(),
            ..LauncherManifest::default()
        };
        assert_eq!(m.check("0.1.9"), VersionStatus::UpdateRequired);
        assert_eq!(m.check("0.2.5"), VersionStatus::UpdateAvailable);
        assert_eq!(m.check("0.3.0"), VersionStatus::UpToDate);
    }
}
