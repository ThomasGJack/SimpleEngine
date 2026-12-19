use std::path::PathBuf;

/// Erreurs du système d'actions, lisibles par un humain comme par une IA.
#[derive(Debug, thiserror::Error)]
pub enum InputError {
    /// Fichier illisible.
    #[error("fichier d'entrées « {path} » illisible : {reason}")]
    Io { path: PathBuf, reason: String },
    /// TOML invalide.
    #[error("fichier d'entrées « {path} » invalide : {reason}")]
    Parse { path: PathBuf, reason: String },
    /// Version non gérée.
    #[error("fichier d'entrées « {path} » : version {found} inconnue (version gérée : {expected})")]
    Version {
        path: PathBuf,
        found: u32,
        expected: u32,
    },
    /// Liaison mal écrite.
    #[error("action « {action} » : liaison « {binding} » invalide : {reason}")]
    Binding {
        action: String,
        binding: String,
        reason: String,
    },
}
