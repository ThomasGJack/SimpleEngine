//! Erreurs du réseau, lisibles par une IA (ce qui manque, ce qui existe).

use std::net::SocketAddr;

/// Erreurs de `se_net`.
#[derive(Debug, thiserror::Error)]
pub enum NetError {
    /// Le port UDP est déjà pris ou l'adresse est invalide.
    #[error(
        "impossible d'écouter sur {addr} : {reason} ; choisis un autre port (--port) ou arrête le serveur qui l'utilise"
    )]
    Bind {
        /// Adresse demandée.
        addr: SocketAddr,
        /// Erreur système.
        reason: String,
    },
    /// Erreur de la couche `netcode` / socket.
    #[error("transport réseau : {0}")]
    Transport(String),
    /// Message reçu illisible.
    #[error("message réseau invalide ({what}) : {reason}")]
    Decode {
        /// Type de message attendu.
        what: &'static str,
        /// Détail.
        reason: String,
    },
    /// Fichier `.seserver` invalide ou introuvable.
    #[error("configuration serveur « {path} » : {reason}")]
    Config {
        /// Chemin du fichier.
        path: String,
        /// Détail (champ manquant, valeur invalide…).
        reason: String,
    },
    /// Composant de réplication inconnu du registre.
    #[error("composant répliqué « {name} » inconnu ; composants enregistrés : {known}")]
    UnknownReplicated {
        /// Nom demandé.
        name: String,
        /// Noms disponibles.
        known: String,
    },
    /// Phase 34 : transfert impossible (joueur ou bot inconnu, adresse manquante…).
    #[error("transfert impossible : {0}")]
    Handoff(String),
    /// Valeur refusée (budget hors limites, joueur inconnu…).
    #[error("{what} : {reason}")]
    InvalidValue {
        /// Ce qui est refusé.
        what: String,
        /// Pourquoi, et ce qui existe.
        reason: String,
    },
}

impl NetError {
    #[cfg(feature = "native")]
    pub(crate) fn transport(err: impl std::fmt::Debug) -> Self {
        Self::Transport(format!("{err:?}"))
    }
}
