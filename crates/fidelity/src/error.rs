//! Erreurs du tableau.

use thiserror::Error;

/// Ce qui empêche de lire une référence ou l'historique.
#[derive(Debug, Error)]
pub enum FidelityError {
    /// Fichier illisible.
    #[error("« {path} » : {reason}")]
    File {
        /// Fichier.
        path: String,
        /// Raison.
        reason: String,
    },
    /// Ligne incomplète ou contradictoire.
    #[error("« {path} », ligne « {line} » : {reason}")]
    Line {
        /// Fichier.
        path: String,
        /// Identifiant de la ligne.
        line: String,
        /// Raison.
        reason: String,
    },
    /// Sujet demandé absent.
    #[error("sujet « {asked} » inconnu ; sujets : {known}")]
    Subject {
        /// Sujet demandé.
        asked: String,
        /// Sujets qui existent.
        known: String,
    },
}
