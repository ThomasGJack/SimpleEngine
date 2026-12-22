//! Trajets chargés en mémoire (ressource ECS), lus une fois depuis les assets.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy_ecs::prelude::Resource;

use crate::{TrailError, TrailFile};

/// Un trajet prêt à rejouer : le fichier et ses longueurs cumulées.
#[derive(Debug, Clone)]
pub struct LoadedTrail {
    /// Contenu.
    pub file: Arc<TrailFile>,
    /// Longueurs cumulées (m), une par échantillon.
    pub lengths: Arc<Vec<f32>>,
}

impl LoadedTrail {
    /// Prépare un trajet.
    #[must_use]
    pub fn new(file: TrailFile) -> Self {
        let lengths = file.cumulative_lengths();
        Self {
            file: Arc::new(file),
            lengths: Arc::new(lengths),
        }
    }
}

/// Bibliothèque des trajets, indexés par chemin relatif aux assets.
#[derive(Resource, Debug, Clone, Default)]
pub struct TrailLibrary {
    root: PathBuf,
    cache: HashMap<String, LoadedTrail>,
}

impl TrailLibrary {
    /// Bibliothèque lisant ses fichiers sous `root` (dossier des assets).
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            cache: HashMap::new(),
        }
    }

    /// Dossier des assets.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Trajet `rel` (chargé au premier appel).
    ///
    /// # Errors
    /// Chemin qui sort des assets, fichier absent ou invalide.
    pub fn get(&mut self, rel: &str) -> Result<LoadedTrail, TrailError> {
        if let Some(t) = self.cache.get(rel) {
            return Ok(t.clone());
        }
        if rel.is_empty()
            || Path::new(rel).is_absolute()
            || rel.split(['/', '\\']).any(|c| c == "..")
        {
            return Err(TrailError::Invalid(format!(
                "chemin de trajet « {rel} » refusé (relatif aux assets, sans « .. »)"
            )));
        }
        let loaded = LoadedTrail::new(TrailFile::load(&se_core::asset_path(&self.root, rel))?);
        self.cache.insert(rel.to_owned(), loaded.clone());
        Ok(loaded)
    }

    /// Place un trajet en mémoire (généré ou tout juste écrit).
    pub fn insert(&mut self, rel: &str, file: TrailFile) {
        self.cache.insert(rel.to_owned(), LoadedTrail::new(file));
    }

    /// Oublie un trajet (le fichier sera relu au prochain usage).
    pub fn invalidate(&mut self, rel: &str) {
        self.cache.remove(rel);
    }

    /// Chemins des trajets en mémoire, triés.
    #[must_use]
    pub fn loaded(&self) -> Vec<String> {
        let mut out: Vec<String> = self.cache.keys().cloned().collect();
        out.sort();
        out
    }
}
