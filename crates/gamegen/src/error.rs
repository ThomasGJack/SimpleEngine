//! Erreurs de `se_gamegen`, lisibles par une IA.

use thiserror::Error;

/// Erreur de génération de jeu.
#[derive(Debug, Error)]
pub enum GameGenError {
    /// Lecture ou écriture d'un fichier.
    #[error("fichier « {path} » : {message}")]
    Io {
        /// Chemin.
        path: String,
        /// Détail.
        message: String,
    },
    /// Fichier invalide.
    #[error("format invalide dans « {path} » : {message}")]
    Format {
        /// Chemin.
        path: String,
        /// Détail.
        message: String,
    },
    /// Demande impossible (description vide, référence inconnue…).
    #[error("{0}")]
    Request(String),
}

impl GameGenError {
    pub(crate) fn io(path: impl AsRef<std::path::Path>, e: &std::io::Error) -> Self {
        Self::Io {
            path: path.as_ref().display().to_string(),
            message: e.to_string(),
        }
    }

    pub(crate) fn format(path: impl AsRef<std::path::Path>, e: impl std::fmt::Display) -> Self {
        Self::Format {
            path: path.as_ref().display().to_string(),
            message: e.to_string(),
        }
    }
}

pub(crate) fn write_file(path: &std::path::Path, text: &str) -> Result<(), GameGenError> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| GameGenError::io(dir, &e))?;
    }
    std::fs::write(path, text).map_err(|e| GameGenError::io(path, &e))
}

pub(crate) fn write_json<T: serde::Serialize>(
    path: &std::path::Path,
    value: &T,
) -> Result<(), GameGenError> {
    let text = serde_json::to_string_pretty(value).map_err(|e| GameGenError::format(path, e))?;
    write_file(path, &(text + "\n"))
}

pub(crate) fn read_json<T: serde::de::DeserializeOwned>(
    path: &std::path::Path,
) -> Result<T, GameGenError> {
    let text = std::fs::read_to_string(path).map_err(|e| GameGenError::io(path, &e))?;
    serde_json::from_str(&text).map_err(|e| GameGenError::format(path, e))
}
