//! Erreurs de `se_ecs`, lisibles par un humain comme par une IA.

/// Erreurs de sérialisation des composants.
#[derive(Debug, thiserror::Error)]
pub enum EcsError {
    /// Nom de composant absent du registre.
    #[error("composant « {name} » inconnu ; composants enregistrés : {known}")]
    UnknownComponent {
        /// Nom demandé.
        name: String,
        /// Noms disponibles, séparés par des virgules.
        known: String,
    },

    /// Le JSON d'un composant ne correspond pas à son type.
    #[error("composant « {name} » invalide : {message}")]
    InvalidComponent {
        /// Nom du composant.
        name: String,
        /// Détail donné par serde (champ manquant, type incorrect…).
        message: String,
    },

    /// Deux composants enregistrés sous le même nom.
    #[error("le nom de composant « {0} » est déjà enregistré")]
    DuplicateName(String),

    /// Entité introuvable dans le monde.
    #[error("entité {0} introuvable")]
    EntityNotFound(String),
}
