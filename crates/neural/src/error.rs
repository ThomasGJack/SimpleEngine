use thiserror::Error;

/// Erreurs des calculs appris.
#[derive(Debug, Error)]
pub enum NeuralError {
    /// Lecture ou écriture d'un fichier.
    #[error("{path} : {source}")]
    Io {
        /// Fichier.
        path: String,
        /// Cause.
        source: std::io::Error,
    },
    /// Fiche ou poids illisibles.
    #[error("calcul appris « {path} » illisible : {message}")]
    Format {
        /// Fichier.
        path: String,
        /// Ce qui ne va pas, et ce qui était attendu.
        message: String,
    },
    /// Apprentissage impossible.
    #[error("apprentissage impossible : {0}")]
    Training(String),
    /// Carte graphique absente ou perdue.
    #[error("carte graphique : {0}")]
    Gpu(String),
}
