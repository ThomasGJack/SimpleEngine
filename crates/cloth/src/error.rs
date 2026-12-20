//! Erreurs du tissu simulé, lisibles par une IA (ce qui manque et ce qui existe).

use thiserror::Error;

/// Erreur de `se_cloth`.
#[derive(Debug, Error)]
pub enum ClothError {
    /// Maillage de vêtement inutilisable.
    #[error("vêtement « {garment} » : {message}")]
    Mesh {
        /// Nom du vêtement.
        garment: String,
        /// Détail.
        message: String,
    },
    /// Fichier de poids `.senedo` invalide.
    #[error("poids NeDO « {origin} » : {message}")]
    Weights {
        /// Chemin ou nom du fichier.
        origin: String,
        /// Détail.
        message: String,
    },
    /// Erreur GPU (calcul wgpu).
    #[error("calcul GPU du tissu : {0}")]
    Gpu(String),
}
