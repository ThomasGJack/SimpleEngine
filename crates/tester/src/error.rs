//! Erreurs du testeur.

/// Ce qui empêche de tester un jeu.
#[derive(Debug, thiserror::Error)]
pub enum TesterError {
    /// Le jeu ne démarre pas.
    #[error("le jeu ne démarre pas : {0}")]
    Start(String),
    /// Départ, enregistrement ou relecture impossible.
    #[error(transparent)]
    Core(#[from] se_core::CoreError),
    /// Fichier illisible ou impossible à écrire.
    #[error("{path} : {reason}")]
    File {
        /// Fichier.
        path: String,
        /// Raison.
        reason: String,
    },
    /// Demande impossible.
    #[error("{0}")]
    Refused(String),
}
