//! Erreurs du sharding, lisibles par une IA (ce qui manque, ce qui existe).

/// Erreurs de `se_shard`.
#[derive(Debug, thiserror::Error)]
pub enum ShardError {
    /// Fichier `.secluster` invalide ou introuvable.
    #[error("carte des zones « {path} » : {reason}")]
    Map {
        /// Chemin du fichier.
        path: String,
        /// Détail (champ manquant, zones qui se chevauchent…).
        reason: String,
    },
    /// Zone ou shard inconnu.
    #[error("shard « {name} » inconnu ; shards connus : {known}")]
    UnknownShard {
        /// Nom demandé.
        name: String,
        /// Noms existants.
        known: String,
    },
    /// Nom de shard déjà pris sur le lien.
    #[error("le nom de shard « {0} » est déjà utilisé ; choisis un autre nom")]
    NameTaken(String),
    /// Lien entre shards coupé ou message illisible.
    #[error("lien entre shards : {0}")]
    Link(String),
    /// Transfert refusé (joueur inconnu, destination invalide…).
    #[error("transfert : {0}")]
    Transfer(String),
    /// Instance : création ou fermeture impossible.
    #[error("instance : {0}")]
    Instance(String),
}

impl From<se_net::NetError> for ShardError {
    fn from(err: se_net::NetError) -> Self {
        Self::Transfer(err.to_string())
    }
}
