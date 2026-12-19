//! Erreurs du lobby, lisibles par une IA (ce qui manque, ce qui existe).

/// Erreurs de `se_lobby`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LobbyError {
    /// Identifiant de compte mal formé.
    #[error(
        "identifiant de compte « {id} » invalide : {reason} ; format attendu « fournisseur:id » (ex. steam:76561198000000000, discord:80351110224678912, dev:alice)"
    )]
    InvalidAccount {
        /// Identifiant reçu.
        id: String,
        /// Détail.
        reason: String,
    },
    /// Fournisseur d'identité non activé sur ce serveur.
    #[error(
        "fournisseur de compte « {provider} » inconnu ou désactivé ; fournisseurs actifs : {known}"
    )]
    UnknownProvider {
        /// Fournisseur demandé.
        provider: String,
        /// Fournisseurs disponibles.
        known: String,
    },
    /// Preuve d'identité refusée par le fournisseur.
    #[error("authentification {provider} refusée : {reason}")]
    AuthRejected {
        /// Fournisseur.
        provider: String,
        /// Détail.
        reason: String,
    },
    /// Appel HTTP impossible ou réponse inattendue.
    #[error("requête HTTP vers {url} : {reason}")]
    Http {
        /// URL appelée (sans secret).
        url: String,
        /// Détail.
        reason: String,
    },
    /// Fichier illisible ou invalide (liste blanche, favoris…).
    #[error("fichier « {path} » : {reason}")]
    File {
        /// Chemin.
        path: String,
        /// Détail.
        reason: String,
    },
    /// Serveur maître injoignable ou réponse refusée.
    #[error("serveur maître {url} : {reason}")]
    Master {
        /// URL du serveur maître.
        url: String,
        /// Détail.
        reason: String,
    },
    /// Fonction Steam demandée sans Steam (feature `steam` absente ou client Steam fermé).
    #[error(
        "{what} demande Steam : {reason} ; compile avec `--features steam`, lance le client Steam (App ID 480 Spacewar pour les tests) ou choisis transport = \"udp\""
    )]
    SteamUnavailable {
        /// Fonction demandée.
        what: String,
        /// Détail.
        reason: String,
    },
    /// Valeur de configuration invalide.
    #[error("configuration du lobby : {0}")]
    Config(String),
}

impl LobbyError {
    pub(crate) fn file(path: &std::path::Path, reason: impl std::fmt::Display) -> Self {
        Self::File {
            path: path.display().to_string(),
            reason: reason.to_string(),
        }
    }
}
