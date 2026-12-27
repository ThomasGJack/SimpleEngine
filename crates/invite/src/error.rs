//! Erreurs de l'invitation, écrites pour le joueur.

/// Ce qui empêche d'inviter ou de rejoindre. Aucun message ne contient d'adresse de joueur.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InviteError {
    /// Code mal écrit.
    #[error("{0}")]
    BadCode(String),
    /// Aucune partie n'a ce code.
    #[error(
        "Aucune partie ouverte avec ce code. Le vérifier avec votre ami : un code ne sert que quelques heures."
    )]
    UnknownCode,
    /// Trop d'essais ratés depuis ce réseau.
    #[error("Trop de codes essayés. Nouvel essai possible dans {seconds} s.")]
    TooManyTries {
        /// Attente avant le prochain essai.
        seconds: u32,
    },
    /// L'hôte n'a pas laissé entrer ce joueur.
    #[error("L'hôte n'a pas accepté la demande.")]
    Refused,
    /// Toutes les places sont prises.
    #[error("La partie est complète.")]
    Full,
    /// Le code ouvre autre chose (un jeu, un projet de l'éditeur, un autre jeu).
    #[error("Ce code ouvre {found}, pas {expected}.")]
    OtherKind {
        /// Ce que le code ouvre.
        found: String,
        /// Ce qui était attendu.
        expected: String,
    },
    /// Version différente du protocole d'invitation.
    #[error("Version différente chez votre ami : installer la même version du jeu des deux côtés.")]
    Version,
    /// Personne ne répond.
    #[error("Pas de réponse. Vérifier la connexion à internet, puis réessayer.")]
    Unreachable,
    /// La partie est terminée ou le joueur en a été retiré.
    #[error("La partie est terminée.")]
    Closed,
    /// Adresse de relais mal écrite (réglage du projet).
    #[error(
        "relais « {address} » illisible : {reason}. Forme attendue : serelais://nom:port/CLÉ, écrite par `serelais` à son démarrage"
    )]
    BadRelay {
        /// Texte lu.
        address: String,
        /// Ce qui ne va pas.
        reason: String,
    },
    /// Le système refuse d'ouvrir une prise réseau, de créer un fil…
    #[error("{what} : {reason}")]
    System {
        /// Ce qui était tenté.
        what: String,
        /// Réponse du système.
        reason: String,
    },
}

impl InviteError {
    /// Erreur du système pendant `what`.
    pub fn system(what: impl Into<String>, reason: impl std::fmt::Display) -> Self {
        Self::System {
            what: what.into(),
            reason: reason.to_string(),
        }
    }
}
