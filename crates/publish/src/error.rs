use std::path::Path;

/// Erreur de publication, avec ce qui manque et quoi faire.
#[derive(Debug, thiserror::Error)]
pub enum PublishError {
    /// Fichier illisible ou impossible à écrire.
    #[error("« {path} » : {reason}")]
    File {
        /// Fichier.
        path: String,
        /// Raison.
        reason: String,
    },
    /// Fiche de page refusée.
    #[error("page du jeu : {0}")]
    Sheet(String),
    /// Le moteur pour navigateur n'est pas sur ce PC.
    #[error(
        "moteur pour navigateur absent de « {0} » : réparer l'installation depuis le hub, ou le \
         compiler avec scripts/moteur-navigateur.sh"
    )]
    NoEngine(String),
    /// La vérification a trouvé de quoi empêcher de jouer.
    #[error("le jeu n'est pas parti : {0}")]
    Blocked(String),
    /// Le service a refusé ou ne répond pas.
    #[error("service de publication ({url}) : {reason}")]
    Service {
        /// Adresse.
        url: String,
        /// Raison.
        reason: String,
    },
    /// Construction de l'archive.
    #[error(transparent)]
    Build(#[from] se_build::BuildError),
    /// Accès au service, sur ce PC.
    #[error(transparent)]
    Creator(#[from] se_creator::CreatorError),
}

impl PublishError {
    pub(crate) fn file(path: &Path, reason: impl std::fmt::Display) -> Self {
        Self::File {
            path: path.display().to_string(),
            reason: reason.to_string(),
        }
    }
}

pub(crate) fn read<T: serde::de::DeserializeOwned>(
    path: &Path,
) -> Result<Option<T>, PublishError> {
    match std::fs::read(path) {
        Ok(data) => serde_json::from_slice(&data)
            .map(Some)
            .map_err(|e| PublishError::file(path, e)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(PublishError::file(path, e)),
    }
}

pub(crate) fn write<T: serde::Serialize>(path: &Path, value: &T) -> Result<(), PublishError> {
    let text = serde_json::to_vec_pretty(value).map_err(|e| PublishError::file(path, e))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| PublishError::file(dir, e))?;
    }
    se_core::write_atomic(path, text).map_err(|e| PublishError::file(path, e))
}
