//! Erreurs de l'installeur, lisibles par un humain comme par une IA.

use std::path::PathBuf;

/// Toutes les erreurs de la bibliothèque `installer`.
#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    #[error("entrée/sortie sur {path} : {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("archive zip invalide ({context}) : {source}")]
    Zip {
        context: String,
        #[source]
        source: zip::result::ZipError,
    },
    #[error("JSON invalide dans {context} : {source}")]
    Json {
        context: String,
        #[source]
        source: serde_json::Error,
    },
    #[error(
        "aucune charge utile dans {exe} : ce binaire est l'installeur nu. \
         Utilise `simpleengine-setup --pack <dossier>` pour fabriquer un installeur complet"
    )]
    NoPayload { exe: PathBuf },
    #[error("charge utile corrompue : {0}")]
    BadPayload(String),
    #[error(
        "fichier corrompu : {path} (SHA-256 attendu {expected}, obtenu {actual}). \
         Relance l'installation ou télécharge à nouveau l'installeur"
    )]
    Integrity {
        path: String,
        expected: String,
        actual: String,
    },
    #[error("composant inconnu « {id} », composants existants : {existing}")]
    UnknownComponent { id: String, existing: String },
    #[error("version {version} non installée, versions installées : {installed}")]
    NotInstalled { version: String, installed: String },
    #[error("chemin refusé dans l'archive : {0} (doit être relatif et sans « .. »)")]
    UnsafePath(String),
    #[error(
        "SimpleEngine est ouvert ({path}) : ferme l'éditeur et les jeux lancés, puis réessaie. \
         Rien n'a été modifié"
    )]
    InUse { path: PathBuf },
    #[error("installation annulée")]
    Cancelled,
    #[error("réseau ({url}) : {message}")]
    Network { url: String, message: String },
    #[error("aucun fichier « {wanted} » dans la release {tag}, fichiers disponibles : {available}")]
    MissingAsset {
        tag: String,
        wanted: String,
        available: String,
    },
    #[error("{0}")]
    System(String),
}

impl SetupError {
    /// Raccourci pour une erreur d'entrée/sortie sur un chemin.
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

/// Résultat de la bibliothèque `installer`.
pub type Result<T> = std::result::Result<T, SetupError>;
