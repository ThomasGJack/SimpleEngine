//! Erreurs lisibles.

use std::path::Path;

/// Erreur des outils pour les créateurs.
#[derive(Debug, thiserror::Error)]
pub enum CreatorError {
    /// Fichier illisible ou impossible à écrire.
    #[error("{path} : {reason}")]
    File {
        /// Chemin.
        path: String,
        /// Raison.
        reason: String,
    },
    /// Le serveur ne répond pas.
    #[error("serveur du créateur injoignable ({url}) : {reason}")]
    Network {
        /// Adresse.
        url: String,
        /// Raison.
        reason: String,
    },
    /// Le serveur a répondu par une erreur.
    #[error("refusé par le serveur du créateur ({status}) : {reason}")]
    Refused {
        /// Code HTTP.
        status: u16,
        /// Message du serveur.
        reason: String,
    },
    /// Adresse refusée.
    #[error(
        "adresse « {0} » refusée : https:// obligatoire (http:// seulement pour 127.0.0.1 et localhost)"
    )]
    Url(String),
    /// Nom invalide.
    #[error("nom de {what} « {name} » invalide : 1 à {max} lettres, chiffres, « - » ou « _ »")]
    Name {
        /// Ce qui est nommé.
        what: &'static str,
        /// Nom reçu.
        name: String,
        /// Longueur maximale.
        max: usize,
    },
    /// Partie absente.
    #[error("partie « {slot} » introuvable ; parties : {known}")]
    UnknownSlot {
        /// Emplacement demandé.
        slot: String,
        /// Emplacements existants.
        known: String,
    },
    /// Partie trop grosse.
    #[error("partie « {slot} » trop grosse : {size} octets, {max} au plus")]
    TooBig {
        /// Emplacement.
        slot: String,
        /// Taille.
        size: usize,
        /// Limite.
        max: usize,
    },
    /// Les sauvegardes en ligne ne sont pas activées par le joueur.
    #[error("sauvegardes en ligne non activées sur ce PC (créer un compte ou entrer un code)")]
    NotLinked,
    /// Hasard indisponible.
    #[error("générateur aléatoire du système : {0}")]
    Random(String),
    /// Le serveur ne démarre pas.
    #[error("serveur du créateur : {0}")]
    Server(String),
}

impl CreatorError {
    pub(crate) fn file(path: &Path, reason: impl std::fmt::Display) -> Self {
        Self::File {
            path: path.display().to_string(),
            reason: reason.to_string(),
        }
    }
}

/// Lit un fichier JSON ; `None` s'il n'existe pas.
pub(crate) fn read_json<T: serde::de::DeserializeOwned>(
    path: &Path,
) -> Result<Option<T>, CreatorError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(CreatorError::file(path, e)),
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|e| CreatorError::file(path, e))
}

/// Écrit un fichier JSON en une fois (jamais à moitié).
pub(crate) fn write_json<T: serde::Serialize>(path: &Path, value: &T) -> Result<(), CreatorError> {
    let text = serde_json::to_string_pretty(value).map_err(|e| CreatorError::file(path, e))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| CreatorError::file(dir, e))?;
    }
    se_core::write_atomic(path, text).map_err(|e| CreatorError::file(path, e))
}
