//! Erreurs du crate physique, lisibles par une IA.

use thiserror::Error;

/// Erreur de la physique.
#[derive(Debug, Error, Clone, PartialEq)]
pub enum PhysicsError {
    /// Dimensions ou matériau d'un collider invalides.
    #[error(
        "collider invalide : {detail} ; formes acceptées : {{\"box\": {{\"half_extents\": [x, y]}}}} ou {{\"circle\": {{\"radius\": r}}}}"
    )]
    InvalidCollider {
        /// Champ et valeur fautifs.
        detail: String,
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
