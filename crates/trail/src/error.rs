//! Erreurs lisibles de Sillage.

use thiserror::Error;

/// Erreur de lecture, d'écriture ou de validation d'un trajet.
#[derive(Debug, Error)]
pub enum TrailError {
    /// Fichier illisible.
    #[error("trajet « {path} » illisible : {reason}")]
    Io {
        /// Chemin du fichier.
        path: String,
        /// Cause.
        reason: String,
    },
    /// JSON invalide.
    #[error("trajet « {path} » : JSON invalide : {reason}")]
    Json {
        /// Chemin du fichier.
        path: String,
        /// Cause.
        reason: String,
    },
    /// Version de fichier inconnue.
    #[error("trajet « {path} » : version {found} inconnue (versions lues : 1 à {supported})")]
    Version {
        /// Chemin du fichier.
        path: String,
        /// Version trouvée.
        found: u32,
        /// Version la plus récente lue par ce moteur.
        supported: u32,
    },
    /// Contenu incohérent.
    #[error("trajet invalide : {0}")]
    Invalid(String),
}
