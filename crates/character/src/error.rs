//! Erreurs des personnages, lisibles par une IA (ce qui manque et ce qui existe).

use thiserror::Error;

/// Erreur de `se_character`.
#[derive(Debug, Error, PartialEq)]
pub enum CharacterError {
    /// Catalogue des pièces illisible.
    #[error("catalogue « {path} » : {message}")]
    Catalog {
        /// Chemin du catalogue.
        path: String,
        /// Détail.
        message: String,
    },
    /// Description de personnage invalide.
    #[error("personnage invalide : {0}")]
    Invalid(String),
    /// Fichier `.secharacter` illisible.
    #[error("fichier « {path} » : {message}")]
    File {
        /// Chemin.
        path: String,
        /// Détail.
        message: String,
    },
}
