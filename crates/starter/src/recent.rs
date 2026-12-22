//! Liste des projets récents, partagée par l'éditeur et le hub (`projets.json`).

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::{StarterError, data_dir};

/// Nom du fichier dans [`data_dir`].
pub const RECENT_FILE: &str = "projets.json";
/// Nombre de projets gardés.
pub const RECENT_LIMIT: usize = 12;

/// Un projet déjà ouvert.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentProject {
    /// Nom affiché.
    pub name: String,
    /// Dossier du projet.
    pub path: PathBuf,
    /// Dernière ouverture (secondes Unix).
    #[serde(default)]
    pub opened: u64,
}

impl RecentProject {
    /// Vrai si le dossier contient encore un projet.
    #[must_use]
    pub fn exists(&self) -> bool {
        crate::project_file_in(&self.path).is_ok()
    }
}

/// Contenu de `projets.json`, du plus récent au plus ancien.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentProjects {
    version: u32,
    /// Projets, le dernier ouvert en premier.
    pub projects: Vec<RecentProject>,
}

impl Default for RecentProjects {
    fn default() -> Self {
        Self {
            version: 1,
            projects: Vec::new(),
        }
    }
}

/// Début d'un `.seproj` : les champs utiles aux listes.
#[derive(Debug, Deserialize)]
pub(crate) struct ProjectHead {
    pub name: String,
    #[serde(default)]
    pub description: String,
}

pub(crate) fn read_head(file: &Path) -> Result<ProjectHead, StarterError> {
    let text = std::fs::read_to_string(file).map_err(StarterError::io(file))?;
    toml::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| StarterError::Unreadable {
        path: file.to_path_buf(),
        reason: e.message().to_owned(),
    })
}

impl RecentProjects {
    /// Emplacement par défaut de la liste.
    #[must_use]
    pub fn default_file() -> PathBuf {
        data_dir().join(RECENT_FILE)
    }

    /// Lit la liste ; vide si le fichier est absent ou abîmé (elle se reconstruit seule).
    #[must_use]
    pub fn load(file: &Path) -> Self {
        std::fs::read_to_string(file)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Écrit la liste (fichier temporaire puis renommage).
    ///
    /// # Errors
    /// Dossier impossible à créer ou à écrire.
    pub fn save(&self, file: &Path) -> Result<(), StarterError> {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(StarterError::io(dir))?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| StarterError::Unreadable {
            path: file.to_path_buf(),
            reason: e.to_string(),
        })?;
        let temporary = file.with_extension(format!("tmp{}", std::process::id()));
        std::fs::write(&temporary, text).map_err(StarterError::io(&temporary))?;
        std::fs::rename(&temporary, file).map_err(StarterError::io(file))
    }

    /// Place un projet en tête, sans doublon.
    pub fn push(&mut self, name: &str, path: &Path) {
        self.remove(path);
        let opened = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        self.projects.insert(
            0,
            RecentProject {
                name: name.to_owned(),
                path: path.to_path_buf(),
                opened,
            },
        );
        self.projects.truncate(RECENT_LIMIT);
    }

    /// Retire un projet de la liste (ses fichiers ne sont pas touchés). Vrai s'il y était.
    pub fn remove(&mut self, path: &Path) -> bool {
        let before = self.projects.len();
        self.projects.retain(|p| p.path != path);
        self.projects.len() != before
    }

    /// Lit la liste de `file`, y place le projet et l'enregistre.
    ///
    /// # Errors
    /// Écriture impossible.
    pub fn remember(file: &Path, name: &str, path: &Path) -> Result<Self, StarterError> {
        let mut list = Self::load(file);
        list.push(name, path);
        list.save(file)?;
        Ok(list)
    }
}
