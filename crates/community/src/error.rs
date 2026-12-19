//! Erreurs des outils communauté.

/// Erreur de `se_community`.
#[derive(Debug, thiserror::Error)]
pub enum CommunityError {
    /// Fichier illisible ou impossible à écrire.
    #[error("« {path} » : {reason}")]
    Io {
        /// Fichier.
        path: String,
        /// Message du système.
        reason: String,
    },
    /// Contenu invalide (JSON, version…).
    #[error("« {path} » invalide : {reason}")]
    Format {
        /// Fichier ou origine.
        path: String,
        /// Détail.
        reason: String,
    },
    /// Requête HTTP échouée.
    #[error("annuaire « {url} » injoignable ou en erreur : {message}")]
    Http {
        /// URL appelée.
        url: String,
        /// Détail.
        message: String,
    },
    /// Démarrage du serveur d'annuaire impossible.
    #[error("annuaire sur « {addr} » : {message}")]
    Server {
        /// Adresse demandée.
        addr: String,
        /// Détail.
        message: String,
    },
    /// Paramètre invalide ou élément introuvable.
    #[error("{0}")]
    Invalid(String),
}

pub(crate) fn io_err(path: &std::path::Path, err: &std::io::Error) -> CommunityError {
    CommunityError::Io {
        path: path.display().to_string(),
        reason: err.to_string(),
    }
}

pub(crate) fn format_err(path: &std::path::Path, err: impl std::fmt::Display) -> CommunityError {
    CommunityError::Format {
        path: path.display().to_string(),
        reason: err.to_string(),
    }
}

/// Lit un fichier JSON versionné, ou `T::default()` s'il n'existe pas.
pub(crate) fn load_json<T: serde::de::DeserializeOwned + Default>(
    path: &std::path::Path,
) -> Result<T, CommunityError> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| format_err(path, e)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(io_err(path, &e)),
    }
}

/// Écrit un fichier JSON indenté (dossier parent créé), via un fichier temporaire.
pub(crate) fn save_json<T: serde::Serialize>(
    path: &std::path::Path,
    value: &T,
) -> Result<(), CommunityError> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| io_err(dir, &e))?;
    }
    let text = serde_json::to_string_pretty(value).map_err(|e| format_err(path, e))? + "\n";
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text).map_err(|e| io_err(&tmp, &e))?;
    std::fs::rename(&tmp, path).map_err(|e| io_err(path, &e))
}

pub(crate) fn check_version(
    path: &std::path::Path,
    found: u32,
    expected: u32,
) -> Result<(), CommunityError> {
    if found == expected {
        Ok(())
    } else {
        Err(format_err(
            path,
            format!("version {found} non gérée (version attendue : {expected})"),
        ))
    }
}
