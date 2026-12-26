//! Erreurs de `se_photo`, lisibles par une IA et par un débutant.

use thiserror::Error;

/// Erreur de la transformation d'une photo en objet.
#[derive(Debug, Error)]
pub enum PhotoError {
    /// Lecture ou écriture d'un fichier.
    #[error("fichier « {path} » : {message}")]
    Io {
        /// Chemin.
        path: String,
        /// Détail.
        message: String,
    },
    /// Fichier de poids abîmé ou inattendu.
    #[error("poids « {path} » : {message}")]
    Weights {
        /// Chemin.
        path: String,
        /// Détail.
        message: String,
    },
    /// Modèle facultatif absent.
    #[error("{0}")]
    Missing(String),
    /// Photo inutilisable (floue, vide, trop petite…).
    #[error("{0}")]
    Photo(String),
    /// Demande impossible.
    #[error("{0}")]
    Request(String),
    /// Carte graphique.
    #[error("carte graphique : {0}")]
    Gpu(String),
    /// Travail arrêté à la demande.
    #[error("transformation arrêtée à votre demande")]
    Cancelled,
}

impl PhotoError {
    pub(crate) fn io(path: impl AsRef<std::path::Path>, e: impl std::fmt::Display) -> Self {
        Self::Io {
            path: path.as_ref().display().to_string(),
            message: e.to_string(),
        }
    }

    pub(crate) fn weights(path: impl AsRef<std::path::Path>, e: impl std::fmt::Display) -> Self {
        Self::Weights {
            path: path.as_ref().display().to_string(),
            message: e.to_string(),
        }
    }
}
