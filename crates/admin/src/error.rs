//! Erreurs de l'administration, lisibles par une IA.

use thiserror::Error;

/// Erreur d'administration.
#[derive(Debug, Error)]
pub enum AdminError {
    /// Fichier de configuration ou de sanctions invalide.
    #[error("« {path} » invalide : {reason}")]
    Config {
        /// Fichier.
        path: String,
        /// Détail.
        reason: String,
    },
    /// Lecture / écriture impossible.
    #[error("« {path} » : {reason}")]
    Io {
        /// Fichier.
        path: String,
        /// Détail.
        reason: String,
    },
    /// Argument ou commande invalide.
    #[error("{0}")]
    Invalid(String),
    /// Démarrage de la console web impossible.
    #[error("console web d'admin : {0}")]
    Web(String),
}

impl AdminError {
    pub(crate) fn io(path: &std::path::Path, e: &std::io::Error) -> Self {
        Self::Io {
            path: path.display().to_string(),
            reason: e.to_string(),
        }
    }
}
