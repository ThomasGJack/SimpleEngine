use std::path::PathBuf;

/// Erreurs de localisation, lisibles par un humain comme par une IA.
#[derive(Debug, thiserror::Error)]
pub enum I18nError {
    /// Dossier ou fichier illisible.
    #[error("fichier de langue « {path} » illisible : {reason}")]
    Io { path: PathBuf, reason: String },
    /// JSON invalide ou champ manquant.
    #[error("fichier de langue « {path} » invalide : {reason}")]
    Parse { path: PathBuf, reason: String },
    /// Version du format non gérée.
    #[error("fichier de langue « {path} » : version {found} inconnue (version gérée : {expected})")]
    Version {
        path: PathBuf,
        found: u32,
        expected: u32,
    },
    /// Langue demandée absente.
    #[error("langue « {wanted} » introuvable ; langues chargées : {available}")]
    UnknownLanguage { wanted: String, available: String },
}
