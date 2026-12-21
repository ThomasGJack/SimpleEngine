//! Erreurs de la boutique, lisibles par une IA.

/// Erreur de `se_store`.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// Fichier illisible.
    #[error("« {path} » : {reason}")]
    Io {
        /// Fichier concerné.
        path: String,
        /// Message du système.
        reason: String,
    },
    /// Catalogue invalide (JSON, version, doublon…).
    #[error("catalogue « {path} » invalide : {reason}")]
    Catalog {
        /// Fichier ou nom du catalogue.
        path: String,
        /// Détail.
        reason: String,
    },
    /// Objet absent du catalogue.
    #[error("objet « {item} » introuvable dans la boutique ; objets existants : {existing}")]
    UnknownItem {
        /// Identifiant demandé.
        item: String,
        /// Identifiants disponibles.
        existing: String,
    },
    /// Solde insuffisant.
    #[error("solde insuffisant : solde {balance} {currency}, prix {price} {currency}")]
    InsufficientFunds {
        /// Solde actuel.
        balance: i64,
        /// Prix total demandé.
        price: i64,
        /// Nom de la monnaie.
        currency: String,
    },
    /// Offre limitée expirée ou pas encore ouverte.
    #[error("offre « {item} » indisponible : {reason}")]
    Unavailable {
        /// Objet.
        item: String,
        /// Raison (« terminée depuis … », « limite de 1 par joueur atteinte »…).
        reason: String,
    },
    /// Objet vendu uniquement contre de l'argent réel (désactivé).
    #[error(
        "paiement réel non activé : « {item} » (SKU {sku}) ne s'achète qu'en argent réel ; \
         l'accord de Thomas est requis avant d'activer tout paiement réel"
    )]
    RealMoneyDisabled {
        /// Objet.
        item: String,
        /// SKU.
        sku: String,
    },
    /// Entité visée absente.
    #[error("{0}")]
    Entity(String),
    /// Paramètre invalide.
    #[error("{0}")]
    Invalid(String),
}

pub(crate) fn io_err(path: &std::path::Path, err: &std::io::Error) -> StoreError {
    StoreError::Io {
        path: path.display().to_string(),
        reason: err.to_string(),
    }
}
