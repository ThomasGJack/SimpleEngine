//! Erreurs des ressources, lisibles par un humain comme par une IA.

use thiserror::Error;

/// Erreur du crate `se_resources`.
#[derive(Debug, Error)]
pub enum ResourceError {
    /// Lecture ou écriture de fichier impossible.
    #[error("fichier « {path} » : {message}")]
    Io {
        /// Chemin concerné.
        path: String,
        /// Message du système.
        message: String,
    },
    /// Manifeste `.seres` invalide.
    #[error("manifeste « {path} » invalide : {message}")]
    Manifest {
        /// Chemin du manifeste.
        path: String,
        /// Détail.
        message: String,
    },
    /// Ressource inconnue.
    #[error("ressource « {name} » introuvable ; ressources existantes : {existing}")]
    NotFound {
        /// Ressource demandée.
        name: String,
        /// Ressources connues, ou « aucune ».
        existing: String,
    },
    /// Dépendance absente ou cycle.
    #[error("ressource « {name} » : {message}")]
    Dependency {
        /// Ressource concernée.
        name: String,
        /// Détail.
        message: String,
    },
    /// Ressource déjà existante (création).
    #[error("ressource « {name} » déjà existante dans « {path} »")]
    AlreadyExists {
        /// Nom.
        name: String,
        /// Dossier.
        path: String,
    },
    /// Nom ou chemin refusé.
    #[error("{0}")]
    Invalid(String),
    /// Scripts en erreur pendant un démarrage (l'ancienne version reste active).
    #[error("ressource « {name} » : {count} script(s) en erreur : {details}")]
    Scripts {
        /// Ressource concernée.
        name: String,
        /// Nombre de scripts en erreur.
        count: usize,
        /// Erreurs (fichier + ligne).
        details: String,
    },
}

pub(crate) fn io(path: &std::path::Path, e: &std::io::Error) -> ResourceError {
    ResourceError::Io {
        path: path.display().to_string(),
        message: e.to_string(),
    }
}
