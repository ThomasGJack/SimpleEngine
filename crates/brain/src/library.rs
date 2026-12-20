//! Bibliothèque des cerveaux chargés (ressource ECS), par chemin relatif à la racine.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use bevy_ecs::resource::Resource;

use crate::error::{BrainError, BrainResult, list_or_none};
use crate::file::{LoadedBrain, load_brain};

/// Cerveaux chargés et erreurs de chargement.
#[derive(Resource, Debug, Clone, Default)]
pub struct BrainLibrary {
    /// Dossier racine du projet (les chemins des `Brain` y sont relatifs).
    pub root: PathBuf,
    brains: BTreeMap<String, Arc<LoadedBrain>>,
    failed: BTreeMap<String, String>,
}

impl BrainLibrary {
    /// Bibliothèque vide sur `root`.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            ..Self::default()
        }
    }

    /// Cerveau déjà chargé.
    #[must_use]
    pub fn get(&self, path: &str) -> Option<&Arc<LoadedBrain>> {
        self.brains.get(path)
    }

    /// Cerveau `path`, chargé au premier besoin. Un échec est retenu (pas de relecture du
    /// disque à chaque tick) jusqu'à [`Self::reload`].
    ///
    /// # Errors
    /// Erreur de chargement (voir [`load_brain`]).
    pub fn get_or_load(&mut self, path: &str) -> Result<Arc<LoadedBrain>, String> {
        if let Some(b) = self.brains.get(path) {
            return Ok(b.clone());
        }
        if let Some(e) = self.failed.get(path) {
            return Err(e.clone());
        }
        match load_brain(&self.root, path) {
            Ok(b) => {
                let b = Arc::new(b);
                self.brains.insert(path.to_owned(), b.clone());
                Ok(b)
            }
            Err(e) => {
                let e = e.to_string();
                self.failed.insert(path.to_owned(), e.clone());
                Err(e)
            }
        }
    }

    /// Relit `path` depuis le disque (après une modification ou un nouvel entraînement).
    ///
    /// # Errors
    /// Erreur de chargement.
    pub fn reload(&mut self, path: &str) -> BrainResult<Arc<LoadedBrain>> {
        self.brains.remove(path);
        self.failed.remove(path);
        match load_brain(&self.root, path) {
            Ok(b) => {
                let b = Arc::new(b);
                self.brains.insert(path.to_owned(), b.clone());
                Ok(b)
            }
            Err(e) => {
                self.failed.insert(path.to_owned(), e.to_string());
                Err(e)
            }
        }
    }

    /// Range un cerveau déjà en mémoire sous `path` (entraînement : candidat à essayer).
    pub fn insert(&mut self, path: &str, brain: Arc<LoadedBrain>) {
        self.failed.remove(path);
        self.brains.insert(path.to_owned(), brain);
    }

    /// Oublie `path` (il sera relu au prochain besoin).
    pub fn forget(&mut self, path: &str) {
        self.brains.remove(path);
        self.failed.remove(path);
    }

    /// Cerveau chargé, ou erreur qui liste les cerveaux connus.
    ///
    /// # Errors
    /// [`BrainError::NotFound`].
    pub fn require(&self, path: &str) -> BrainResult<&Arc<LoadedBrain>> {
        self.brains.get(path).ok_or_else(|| BrainError::NotFound {
            name: path.to_owned(),
            known: list_or_none(self.brains.keys()),
        })
    }

    /// Chemins chargés.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.brains.keys().map(String::as_str)
    }

    /// Erreurs de chargement retenues (chemin → message).
    #[must_use]
    pub fn failures(&self) -> &BTreeMap<String, String> {
        &self.failed
    }
}
