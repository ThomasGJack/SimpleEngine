//! Erreurs lisibles par une IA : ce qui manque et ce qui existe.

/// Erreur d'animation.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum AnimError {
    /// Modèle `.glb` absent ou invalide.
    #[error("modèle « {path} » illisible : {reason}")]
    Model {
        /// Chemin essayé.
        path: String,
        /// Raison.
        reason: String,
    },
    /// Graphe `.seanimgraph` absent ou invalide.
    #[error("graphe d'animation « {path} » : {reason}")]
    Graph {
        /// Chemin du graphe.
        path: String,
        /// Raison (avec ce qui existe).
        reason: String,
    },
    /// Clip inconnu.
    #[error("clip « {clip} » introuvable dans « {model} » ; clips existants : {known}")]
    UnknownClip {
        /// Clip demandé.
        clip: String,
        /// Modèle.
        model: String,
        /// Clips du modèle.
        known: String,
    },
    /// Os inconnu.
    #[error("os « {bone} » introuvable dans « {model} » ; os existants : {known}")]
    UnknownBone {
        /// Os demandé.
        bone: String,
        /// Modèle.
        model: String,
        /// Os du modèle.
        known: String,
    },
}
