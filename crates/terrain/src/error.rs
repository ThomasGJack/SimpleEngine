//! Erreurs du terrain, lisibles par une IA (ce qui manque et ce qui existe).

use thiserror::Error;

/// Erreur du crate `se_terrain`.
#[derive(Debug, Error)]
pub enum TerrainError {
    /// Paramètre invalide (taille, rayon, couche inconnue…).
    #[error("{0}")]
    Invalid(String),
    /// Fichier illisible ou impossible à écrire.
    #[error("fichier « {path} » : {message}")]
    Io {
        /// Chemin concerné.
        path: String,
        /// Détail.
        message: String,
    },
    /// Contenu d'un fichier invalide (JSON, PNG, version).
    #[error("fichier « {path} » invalide : {message}")]
    Format {
        /// Chemin concerné.
        path: String,
        /// Détail.
        message: String,
    },
}

impl TerrainError {
    pub(crate) fn io(path: impl std::fmt::Display, e: impl std::fmt::Display) -> Self {
        Self::Io {
            path: path.to_string(),
            message: e.to_string(),
        }
    }

    pub(crate) fn format(path: impl std::fmt::Display, e: impl std::fmt::Display) -> Self {
        Self::Format {
            path: path.to_string(),
            message: e.to_string(),
        }
    }
}
