//! Format `.semanifest` : liste des assets d'un dossier avec hash, taille et zone.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{AssetError, hash_file};

/// Version actuelle du format `.semanifest`.
pub const MANIFEST_VERSION: u32 = 1;
/// Extension des manifestes.
pub const MANIFEST_EXTENSION: &str = "semanifest";
/// Fiches d'asset de l'éditeur (`.semeta`, phase 133) : jamais envoyées aux joueurs.
const SHEET_EXTENSION: &str = "semeta";
/// Zone des assets hors de `zones/<nom>/` : toujours téléchargée.
pub const COMMON_ZONE: &str = "common";

/// Un fichier du manifeste.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetEntry {
    /// SHA-256 du contenu (hexadécimal).
    pub hash: String,
    /// Taille en octets.
    pub size: u64,
    /// Zone de chargement (voir [`zone_of`]).
    pub zone: String,
}

/// Manifeste d'un dossier d'assets (fichier `.semanifest`, JSON).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetManifest {
    /// Version du format ([`MANIFEST_VERSION`]).
    pub version: u32,
    /// Numéro de publication, augmenté à chaque changement côté serveur.
    pub revision: u64,
    /// Fichiers par chemin relatif (séparateur `/`), triés.
    pub files: BTreeMap<String, AssetEntry>,
}

impl Default for AssetManifest {
    fn default() -> Self {
        Self {
            version: MANIFEST_VERSION,
            revision: 0,
            files: BTreeMap::new(),
        }
    }
}

/// Différences entre deux manifestes (chemins triés).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ManifestChanges {
    /// Nouveaux fichiers.
    pub added: Vec<String>,
    /// Fichiers dont le contenu a changé.
    pub changed: Vec<String>,
    /// Fichiers disparus.
    pub removed: Vec<String>,
}

impl ManifestChanges {
    /// `true` si rien n'a changé.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.removed.is_empty()
    }
}

/// Zone d'un chemin d'asset : `zones/foret/arbre.png` → `foret` ; tout le reste →
/// [`COMMON_ZONE`]. Le client ne télécharge que les zones qu'il demande (plus `common`).
#[must_use]
pub fn zone_of(path: &str) -> &str {
    let mut parts = path.split('/');
    match (parts.next(), parts.next(), parts.next()) {
        (Some("zones"), Some(zone), Some(_)) if !zone.is_empty() => zone,
        _ => COMMON_ZONE,
    }
}

fn skipped(name: &str) -> bool {
    name.starts_with('.')
        || Path::new(name)
            .extension()
            .is_some_and(|e| e == MANIFEST_EXTENSION || e == SHEET_EXTENSION)
}

fn scan_dir(
    root: &Path,
    dir: &Path,
    files: &mut BTreeMap<String, AssetEntry>,
) -> Result<(), AssetError> {
    let entries = std::fs::read_dir(dir).map_err(|e| AssetError::io(dir, &e))?;
    for entry in entries {
        let entry = entry.map_err(|e| AssetError::io(dir, &e))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if skipped(&name) {
            continue;
        }
        let path = entry.path();
        let kind = entry.file_type().map_err(|e| AssetError::io(&path, &e))?;
        if kind.is_dir() {
            scan_dir(root, &path, files)?;
        } else if kind.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let (hash, size) = hash_file(&path)?;
            let zone = zone_of(&rel).to_owned();
            files.insert(rel, AssetEntry { hash, size, zone });
        }
    }
    Ok(())
}

impl AssetManifest {
    /// Manifeste de tous les fichiers de `root` (sous-dossiers compris), révision 0.
    /// Les fichiers et dossiers cachés (`.xxx`) et les `.semanifest` sont ignorés.
    ///
    /// # Errors
    /// [`AssetError::Io`] si un dossier ou un fichier est illisible.
    pub fn scan(root: &Path) -> Result<Self, AssetError> {
        let mut files = BTreeMap::new();
        scan_dir(root, root, &mut files)?;
        Ok(Self {
            version: MANIFEST_VERSION,
            revision: 0,
            files,
        })
    }

    /// Lit un `.semanifest`.
    ///
    /// # Errors
    /// [`AssetError::Io`], [`AssetError::Manifest`] ou [`AssetError::Version`].
    pub fn load(path: &Path) -> Result<Self, AssetError> {
        let text = std::fs::read_to_string(path).map_err(|e| AssetError::io(path, &e))?;
        Self::from_json(&text, &path.display().to_string())
    }

    /// Lit un manifeste JSON ; `origin` (chemin ou URL) sert aux messages d'erreur.
    ///
    /// # Errors
    /// [`AssetError::Manifest`] ou [`AssetError::Version`].
    pub fn from_json(text: &str, origin: &str) -> Result<Self, AssetError> {
        let manifest: Self = serde_json::from_str(text).map_err(|e| AssetError::Manifest {
            path: origin.to_owned(),
            message: e.to_string(),
        })?;
        if manifest.version != MANIFEST_VERSION {
            return Err(AssetError::Version {
                path: origin.to_owned(),
                found: manifest.version,
                expected: MANIFEST_VERSION,
            });
        }
        Ok(manifest)
    }

    /// JSON indenté, déterministe (chemins triés).
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).unwrap_or_default();
        text.push('\n');
        text
    }

    /// Écrit le manifeste (fichier temporaire puis renommage : jamais à moitié écrit).
    ///
    /// # Errors
    /// [`AssetError::Io`].
    pub fn save(&self, path: &Path) -> Result<(), AssetError> {
        let tmp = path.with_extension("semanifest.tmp");
        std::fs::write(&tmp, self.to_json()).map_err(|e| AssetError::io(&tmp, &e))?;
        std::fs::rename(&tmp, path).map_err(|e| AssetError::io(path, &e))
    }

    /// Zones présentes, triées.
    #[must_use]
    pub fn zones(&self) -> BTreeSet<String> {
        self.files.values().map(|e| e.zone.clone()).collect()
    }

    /// Ce qui a changé pour passer de `self` à `newer` (le contenu seul compte).
    #[must_use]
    pub fn changes_to(&self, newer: &Self) -> ManifestChanges {
        let mut changes = ManifestChanges::default();
        for (path, entry) in &newer.files {
            match self.files.get(path) {
                None => changes.added.push(path.clone()),
                Some(old) if old.hash != entry.hash => changes.changed.push(path.clone()),
                Some(_) => {}
            }
        }
        changes.removed = self
            .files
            .keys()
            .filter(|p| !newer.files.contains_key(*p))
            .cloned()
            .collect();
        changes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_come_from_zones_folder() {
        assert_eq!(zone_of("zones/foret/arbre.png"), "foret");
        assert_eq!(zone_of("zones/foret/sous/arbre.png"), "foret");
        assert_eq!(zone_of("zones/foret"), COMMON_ZONE);
        assert_eq!(zone_of("test/smiley.png"), COMMON_ZONE);
    }

    #[test]
    fn scan_is_deterministic_and_round_trips() {
        let dir = std::env::temp_dir().join(format!("se_assets_scan_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("zones/ville")).unwrap();
        std::fs::create_dir_all(dir.join(".cache")).unwrap();
        std::fs::write(dir.join("a.png"), b"a").unwrap();
        std::fs::write(dir.join("zones/ville/b.png"), b"bb").unwrap();
        std::fs::write(dir.join(".cache/x"), b"x").unwrap();
        std::fs::write(dir.join("vieux.semanifest"), b"{}").unwrap();
        let m = AssetManifest::scan(&dir).unwrap();
        assert_eq!(
            m.files.keys().collect::<Vec<_>>(),
            ["a.png", "zones/ville/b.png"]
        );
        assert_eq!(m.files["zones/ville/b.png"].zone, "ville");
        assert_eq!(m.files["zones/ville/b.png"].size, 2);
        let path = dir.join("out.semanifest");
        m.save(&path).unwrap();
        assert_eq!(AssetManifest::load(&path).unwrap(), m);
        assert_eq!(AssetManifest::scan(&dir).unwrap(), m);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_version_is_explained() {
        let err = AssetManifest::from_json(r#"{"version": 9, "revision": 0, "files": {}}"#, "x")
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("version 9") && err.contains("attendue : 1"),
            "{err}"
        );
    }
}
