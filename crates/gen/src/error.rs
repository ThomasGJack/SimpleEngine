//! Erreurs de `se_gen`, lisibles par une IA.

use thiserror::Error;

/// Erreur de génération.
#[derive(Debug, Error)]
pub enum GenError {
    /// Lecture ou écriture d'un fichier.
    #[error("fichier « {path} » : {message}")]
    Io {
        /// Chemin.
        path: String,
        /// Détail.
        message: String,
    },
    /// Fichier de données invalide.
    #[error("format invalide dans « {path} » : {message}")]
    Format {
        /// Chemin ou origine.
        path: String,
        /// Détail.
        message: String,
    },
    /// Demande impossible à satisfaire (description vide, image vide…).
    #[error("{0}")]
    Request(String),
    /// Fournisseur externe (non configuré, refus…).
    #[error("fournisseur « {provider} » : {message}")]
    Provider {
        /// Nom du fournisseur.
        provider: String,
        /// Détail.
        message: String,
    },
}

impl GenError {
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
