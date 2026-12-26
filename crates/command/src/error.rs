//! Erreurs des commandes, lisibles par un humain comme par une IA.

use se_ecs::EcsError;

/// Erreur d'exécution d'une commande. Le monde n'est pas modifié quand elle survient.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CommandError {
    /// Identifiant d'entité inconnu.
    #[error("entité {id} introuvable ; IDs existants : {existing}")]
    EntityNotFound {
        /// ID demandé.
        id: u64,
        /// IDs présents (tronqués au-delà de 50), ou « aucun ».
        existing: String,
    },

    /// Une entité porte déjà cet identifiant (création avec ID imposé).
    #[error("l'ID d'entité {0} est déjà utilisé")]
    IdAlreadyUsed(u64),

    /// Composant absent de l'entité (lecture ou retrait).
    #[error("l'entité {id} n'a pas de composant « {name} » ; composants présents : {present}")]
    ComponentMissing {
        /// ID de l'entité.
        id: u64,
        /// Composant demandé.
        name: String,
        /// Composants présents, ou « aucun ».
        present: String,
    },

    /// Erreur du registre (composant inconnu, JSON invalide…).
    #[error("{0}")]
    Ecs(String),

    /// Lecture ou écriture de fichier impossible ([`crate::Command::WriteFile`]).
    #[error("{0}")]
    Io(String),

    /// Refusée par la garde de l'historique ([`crate::CommandHistory::set_guard`]).
    #[error("{0}")]
    Refused(String),

    /// Rien à annuler / rétablir.
    #[error("{0}")]
    NothingTo(&'static str),
}

impl From<EcsError> for CommandError {
    fn from(e: EcsError) -> Self {
        Self::Ecs(e.to_string())
    }
}
