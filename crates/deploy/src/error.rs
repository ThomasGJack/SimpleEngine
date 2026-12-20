//! Erreurs du déploiement, lisibles par une IA : ce qui manque et ce qui existe.

use thiserror::Error;

/// Erreur de `se_deploy`.
#[derive(Debug, Error)]
pub enum DeployError {
    /// Horaire de redémarrage invalide.
    #[error(
        "horaire « {value} » invalide : {reason} ; format attendu « HH:MM » sur 24 h (ex. \"04:00\", \"16:30\")"
    )]
    Schedule {
        /// Valeur fautive.
        value: String,
        /// Raison.
        reason: String,
    },
    /// Fichier `.sedeploy` invalide.
    #[error("cible de déploiement « {path} » invalide : {reason}")]
    Target {
        /// Fichier.
        path: String,
        /// Raison.
        reason: String,
    },
    /// Configuration S3 incomplète.
    #[error("{0}")]
    S3Config(String),
    /// Requête S3 refusée ou impossible.
    #[error("S3 {operation} « {target} » : {reason}")]
    S3 {
        /// Opération (PUT, GET, DELETE…).
        operation: String,
        /// Bucket ou clé visée.
        target: String,
        /// Raison (code HTTP + message du serveur).
        reason: String,
    },
    /// Lecture / écriture de fichier.
    #[error("fichier « {path} » : {reason}")]
    Io {
        /// Fichier ou dossier.
        path: String,
        /// Raison.
        reason: String,
    },
    /// Commande externe (docker, ssh, cargo, pg_dump…) échouée.
    #[error("commande « {command} » : {reason}")]
    Command {
        /// Commande lancée.
        command: String,
        /// Raison (code de sortie, dernières lignes).
        reason: String,
    },
    /// Le serveur déployé ne répond pas.
    #[error("le serveur {addr} ne répond pas : {reason}")]
    Probe {
        /// Adresse visée.
        addr: String,
        /// Raison.
        reason: String,
    },
}

impl DeployError {
    pub(crate) fn io(path: &std::path::Path, e: &dyn std::fmt::Display) -> Self {
        Self::Io {
            path: path.display().to_string(),
            reason: e.to_string(),
        }
    }
}
