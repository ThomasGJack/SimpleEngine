//! Cache client : objets nommés par leur hash + index (`index.semanifest`).
//!
//! Un fichier remplacé côté serveur a un nouveau hash, donc un nouvel objet : l'ancien
//! reste lisible jusqu'à la purge, qui retire tout objet que l'index ne référence plus.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::{AssetEntry, AssetError, AssetManifest, hash_bytes};

/// Nom du fichier d'index dans le dossier du cache.
pub const CACHE_INDEX_FILE: &str = "index.semanifest";
const OBJECTS_DIR: &str = "objects";

/// Cache d'assets d'un client.
#[derive(Debug, Clone)]
pub struct AssetCache {
    root: PathBuf,
    index: AssetManifest,
}

fn object_name(path: &str, entry: &AssetEntry) -> String {
    // L'extension est gardée pour les outils qui en dépendent (décodeurs, débogage).
    match Path::new(path).extension().and_then(|e| e.to_str()) {
        Some(ext) => format!("{}.{ext}", entry.hash),
        None => entry.hash.clone(),
    }
}

impl AssetCache {
    /// Ouvre (ou crée) le cache du dossier `root`. Un index absent ou illisible donne un
    /// cache vide : tout sera retéléchargé.
    ///
    /// # Errors
    /// [`AssetError::Io`] si le dossier ne peut pas être créé.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, AssetError> {
        let root = root.into();
        let objects = root.join(OBJECTS_DIR);
        std::fs::create_dir_all(&objects).map_err(|e| AssetError::io(&objects, &e))?;
        let index = AssetManifest::load(&root.join(CACHE_INDEX_FILE)).unwrap_or_default();
        Ok(Self { root, index })
    }

    /// Dossier du cache.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Index actuel : ce que le cache contient, par chemin d'asset.
    #[must_use]
    pub fn index(&self) -> &AssetManifest {
        &self.index
    }

    /// Fichier de l'objet de `path` dans le cache, si l'index le connaît.
    #[must_use]
    pub fn resolve(&self, path: &str) -> Option<PathBuf> {
        resolve_in(&self.root, &self.index, path)
    }

    /// Écrit le contenu de `path` après avoir vérifié son hash (écriture atomique).
    ///
    /// # Errors
    /// [`AssetError::HashMismatch`] si le contenu ne correspond pas, [`AssetError::Io`].
    pub fn store(&self, path: &str, entry: &AssetEntry, bytes: &[u8]) -> Result<(), AssetError> {
        let found = hash_bytes(bytes);
        if found != entry.hash {
            return Err(AssetError::HashMismatch {
                path: path.to_owned(),
                expected: entry.hash.clone(),
                found,
            });
        }
        let target = self.root.join(OBJECTS_DIR).join(object_name(path, entry));
        if target.is_file() {
            return Ok(()); // même contenu déjà présent (fichier dupliqué)
        }
        let tmp = target.with_extension("part");
        std::fs::write(&tmp, bytes).map_err(|e| AssetError::io(&tmp, &e))?;
        std::fs::rename(&tmp, &target).map_err(|e| AssetError::io(&target, &e))
    }

    /// Contenu déjà téléchargé, même si l'index ne le cite pas encore : un téléchargement coupé
    /// reprend au fichier suivant.
    #[must_use]
    pub fn holds(&self, path: &str, entry: &AssetEntry) -> bool {
        self.root
            .join(OBJECTS_DIR)
            .join(object_name(path, entry))
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() == entry.size)
    }

    /// Remplace l'index et l'écrit sur le disque. Les objets doivent déjà être stockés.
    ///
    /// # Errors
    /// [`AssetError::Io`].
    pub fn commit(&mut self, index: AssetManifest) -> Result<(), AssetError> {
        index.save(&self.root.join(CACHE_INDEX_FILE))?;
        self.index = index;
        Ok(())
    }

    /// Supprime les objets que l'index ne référence plus. Renvoie les noms supprimés.
    ///
    /// # Errors
    /// [`AssetError::Io`] si le dossier des objets est illisible.
    pub fn purge(&self) -> Result<Vec<String>, AssetError> {
        let keep: BTreeSet<String> = self
            .index
            .files
            .iter()
            .map(|(p, e)| object_name(p, e))
            .collect();
        let dir = self.root.join(OBJECTS_DIR);
        let mut removed = Vec::new();
        for entry in std::fs::read_dir(&dir).map_err(|e| AssetError::io(&dir, &e))? {
            let entry = entry.map_err(|e| AssetError::io(&dir, &e))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if !keep.contains(&name) && std::fs::remove_file(entry.path()).is_ok() {
                removed.push(name);
            }
        }
        removed.sort();
        Ok(removed)
    }

    /// Noms des objets présents sur le disque, triés (tests, diagnostic).
    ///
    /// # Errors
    /// [`AssetError::Io`].
    pub fn object_files(&self) -> Result<Vec<String>, AssetError> {
        let dir = self.root.join(OBJECTS_DIR);
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .map_err(|e| AssetError::io(&dir, &e))?
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        Ok(names)
    }
}

/// Résout `path` dans un cache de racine `root` décrit par `index` (sans ouvrir le cache).
#[must_use]
pub fn resolve_in(root: &Path, index: &AssetManifest, path: &str) -> Option<PathBuf> {
    index
        .files
        .get(path)
        .map(|e| root.join(OBJECTS_DIR).join(object_name(path, e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_checks_hash_and_purge_removes_unreferenced() {
        let dir = std::env::temp_dir().join(format!("se_assets_cache_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut cache = AssetCache::open(&dir).unwrap();
        let v1 = AssetEntry {
            hash: hash_bytes(b"v1"),
            size: 2,
            zone: "common".into(),
        };
        let bad = AssetEntry {
            hash: "00".into(),
            ..v1.clone()
        };
        assert!(matches!(
            cache.store("a.png", &bad, b"v1"),
            Err(AssetError::HashMismatch { .. })
        ));
        cache.store("a.png", &v1, b"v1").unwrap();
        let mut index = AssetManifest::default();
        index.files.insert("a.png".into(), v1.clone());
        cache.commit(index.clone()).unwrap();
        assert_eq!(
            std::fs::read(cache.resolve("a.png").unwrap()).unwrap(),
            b"v1"
        );

        let v2 = AssetEntry {
            hash: hash_bytes(b"v2"),
            ..v1.clone()
        };
        cache.store("a.png", &v2, b"v2").unwrap();
        index.files.insert("a.png".into(), v2.clone());
        cache.commit(index).unwrap();
        assert_eq!(cache.purge().unwrap(), [format!("{}.png", v1.hash)]);
        assert_eq!(cache.object_files().unwrap(), [format!("{}.png", v2.hash)]);
        // Réouverture : l'index est relu.
        let reopened = AssetCache::open(&dir).unwrap();
        assert_eq!(
            std::fs::read(reopened.resolve("a.png").unwrap()).unwrap(),
            b"v2"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
