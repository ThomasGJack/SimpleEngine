//! Erreurs de `se_ecs`, lisibles par un humain comme par une IA.

/// Erreurs de sérialisation des composants.
#[derive(Debug, thiserror::Error)]
pub enum EcsError {
    /// Nom de composant absent du registre.
    #[error("composant « {name} » inconnu ; {known}")]
    UnknownComponent {
        /// Nom demandé.
        name: String,
        /// Ce qui existe : noms proches, puis liste (voir `ComponentRegistry::unknown`).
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

    /// Le lien parent / enfant formerait une boucle.
    #[error(
        "impossible d'attacher l'entité {child} à l'entité {parent} : cela formerait une boucle ({parent} est {child} elle-même ou l'un de ses descendants)"
    )]
    AttachCycle {
        /// Enfant demandé.
        child: String,
        /// Parent demandé.
        parent: String,
    },

    /// Parent désigné par un ID qui n'existe pas.
    #[error("parent {id} introuvable ; IDs existants : {existing}")]
    ParentNotFound {
        /// ID demandé.
        id: u64,
        /// IDs présents, ou « aucun ».
        existing: String,
    },
}
