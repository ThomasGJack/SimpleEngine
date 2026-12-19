use std::path::PathBuf;

/// Erreurs audio, lisibles par un humain comme par une IA.
#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    /// Aucun périphérique audio utilisable.
    #[error(
        "impossible d'ouvrir la sortie audio : {0} (utiliser AudioEngine::new_silent pour un moteur muet)"
    )]
    Device(String),
    /// Le fichier son n'a pas pu être lu ou décodé.
    #[error("son « {path} » illisible : {reason} (formats acceptés : .ogg, .wav)")]
    Load { path: PathBuf, reason: String },
    /// Trop de sons ou de bus en même temps.
    #[error("limite kira atteinte : {0}")]
    Limit(String),
    /// Nom de bus inconnu.
    #[error("bus audio « {name} » inconnu ; bus existants : music, effects, ui")]
    UnknownBus { name: String },
    /// Fichier de réglages invalide.
    #[error("réglages audio « {path} » : {reason}")]
    Settings { path: PathBuf, reason: String },
}
