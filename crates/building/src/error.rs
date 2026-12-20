//! Refus et erreurs du monde modifiable, lisibles par un humain comme par une IA : chaque
//! message dit ce qui manque **et** ce qui existe.

/// Requête refusée par le serveur, ou erreur d'application.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BuildError {
    /// Argument invalide (rotation, niveau, taille…).
    #[error("requête invalide : {0}")]
    Invalid(String),
    /// Objet introuvable (uid, espèce, type de meuble…).
    #[error("{0}")]
    NotFound(String),
    /// Place déjà prise.
    #[error("place occupée : {0}")]
    Occupied(String),
    /// Règle de soutien non respectée (mur sans sol, démolition d'un appui…).
    #[error("soutien : {0}")]
    Unsupported(String),
    /// Permission refusée (propriété, colocataires, clés).
    #[error("permission refusée : {0}")]
    Denied(String),
    /// Ressources insuffisantes.
    #[error("ressources insuffisantes : {0}")]
    Cost(String),
    /// Action impossible dans l'état actuel (plante pas mûre, souche…).
    #[error("{0}")]
    State(String),
    /// La commande n'a pas pu être appliquée au monde.
    #[error("commande refusée par le monde : {0}")]
    Command(String),
    /// Monde modifiable absent (installer `se_building::install`).
    #[error(
        "le monde modifiable n'est pas installé dans ce moteur (se_building::install) ; \
         il l'est automatiquement sur le serveur et par les outils MCP de construction"
    )]
    NotInstalled,
}

impl From<se_command::CommandError> for BuildError {
    fn from(e: se_command::CommandError) -> Self {
        Self::Command(e.to_string())
    }
}
