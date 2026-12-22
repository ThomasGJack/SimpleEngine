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
    #[error("bus audio « {name} » inconnu ; bus existants : {known}")]
    UnknownBus { name: String, known: String },
    /// Mixage inconnu.
    #[error("mixage « {name} » inconnu ; mixages existants : {known}")]
    UnknownMix { name: String, known: String },
    /// Console de mixage invalide.
    #[error("console de mixage « {path} » : {reason}")]
    Mixer { path: PathBuf, reason: String },
    /// Fichier de réglages invalide.
    #[error("réglages audio « {path} » : {reason}")]
    Settings { path: PathBuf, reason: String },
    /// Fichier son impossible à écrire.
    #[error("écriture de « {path} » impossible : {reason}")]
    Write { path: PathBuf, reason: String },
    /// Choix d'écoute inconnu.
    #[error("écoute « {name} » inconnue ; choix : auto, headphones, speakers")]
    UnknownListening { name: String },
    /// Préréglage de réverbération inconnu.
    #[error("préréglage de réverbération « {name} » inconnu ; préréglages : {known}")]
    UnknownPreset { name: String, known: String },
    /// État musical inconnu.
    #[error("état musical « {name} » inconnu ; états définis : {known}")]
    UnknownMusicState { name: String, known: String },
    /// Fichier de musique dynamique invalide.
    #[error("musique dynamique « {path} » : {reason}")]
    Music { path: PathBuf, reason: String },
}
