//! Erreurs de `se_populate`, lisibles par une IA.

use thiserror::Error;

/// Erreur de placement, de kit ou de génération de ville.
#[derive(Debug, Error, Clone, PartialEq)]
pub enum PopulateError {
    /// Fichier de kit ou d'instances illisible.
    #[error("fichier « {path} » invalide : {reason}")]
    InvalidFile {
        /// Chemin ou nom du fichier.
        path: String,
        /// Raison.
        reason: String,
    },
    /// Version de fichier non prise en charge.
    #[error("fichier « {path} » : version {found} non prise en charge (attendue : {expected})")]
    Version {
        /// Fichier.
        path: String,
        /// Version lue.
        found: u32,
        /// Version attendue.
        expected: u32,
    },
    /// Pièce absente du kit.
    #[error("pièce « {kind} » absente du kit « {kit} » ; pièces disponibles : {available}")]
    MissingPiece {
        /// Sorte demandée.
        kind: String,
        /// Nom du kit.
        kit: String,
        /// Pièces du kit.
        available: String,
    },
    /// Paramètre invalide.
    #[error("paramètre invalide : {0}")]
    InvalidParam(String),
    /// Espèce de végétation inconnue.
    #[error("espèce « {name} » inconnue ; espèces : {available}")]
    UnknownSpecies {
        /// Nom demandé.
        name: String,
        /// Espèces connues.
        available: String,
    },
}
