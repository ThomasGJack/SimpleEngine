//! Erreurs du crate physique, lisibles par une IA.

use thiserror::Error;

/// Erreur de la physique.
#[derive(Debug, Error, Clone, PartialEq)]
pub enum PhysicsError {
    /// Dimensions ou matériau d'un collider invalides.
    #[error(
        "collider invalide : {detail} ; formes acceptées : {shapes}",
        shapes = crate::shape2d::SHAPES_2D
    )]
    InvalidCollider {
        /// Champ et valeur fautifs.
        detail: String,
    },
    /// Articulation ignorée, avec la raison (phase 116).
    #[error("articulation {index} de l'entité {entity} ignorée : {reason}")]
    JointSkipped {
        /// ID stable de l'entité qui la porte.
        entity: String,
        /// Rang dans `links`, à partir de 0.
        index: usize,
        /// Raison lisible.
        reason: String,
    },
    /// Entité ignorée par la physique, avec la raison.
    #[error("entité {entity} ignorée par la physique : {reason}")]
    EntitySkipped {
        /// ID stable (ou index ECS si l'entité n'a pas encore d'ID).
        entity: String,
        /// Raison lisible.
        reason: String,
    },
}
