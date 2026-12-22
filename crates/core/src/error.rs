//! Erreurs de `se_core`, lisibles par un humain comme par une IA.

use std::path::PathBuf;

/// Toutes les erreurs que peut renvoyer `se_core`.
#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    /// Lecture ou écriture de fichier impossible.
    #[error("impossible {action} « {path} » : {source}")]
    Io {
        /// « de lire » ou « d'écrire ».
        action: &'static str,
        /// Fichier concerné.
        path: PathBuf,
        /// Erreur système d'origine.
        source: std::io::Error,
    },

    /// Le fichier n'est pas un JSON de scène valide.
    #[error("scène {origin} invalide : {message}")]
    SceneFormat {
        /// Fichier ou origine du texte.
        origin: String,
        /// Détail donné par serde (ligne, colonne, champ attendu…).
        message: String,
    },

    /// Version de fichier non prise en charge.
    #[error(
        "scène {origin} en version {found}, non prise en charge : ce moteur lit les versions 1 à {supported}"
    )]
    UnsupportedVersion {
        /// Fichier ou origine du texte.
        origin: String,
        /// Version trouvée dans le fichier.
        found: u32,
        /// Dernière version connue.
        supported: u32,
    },

    /// Une entité de la scène est invalide.
    #[error("scène {origin}, entité n° {index}{name} : {source}")]
    SceneEntity {
        /// Fichier ou origine du texte.
        origin: String,
        /// Position de l'entité dans la liste `entities` (à partir de 0).
        index: usize,
        /// « (« nom ») » si l'entité a un composant `Name`, sinon vide.
        name: String,
        /// Erreur du composant.
        source: se_ecs::EcsError,
    },

    /// Prefab `.seprefab` invalide (phase 60).
    #[error("prefab « {origin} » : {reason}")]
    Prefab {
        /// Fichier concerné (relatif au dossier des assets).
        origin: String,
        /// Explication lisible (ce qui manque, ce qui existe).
        reason: String,
    },

    /// Erreur de sérialisation d'un composant.
    #[error(transparent)]
    Ecs(#[from] se_ecs::EcsError),

    /// Enregistrement ou relecture d'une partie (phase 111).
    #[error("partie enregistrée : {0}")]
    Session(String),

    /// Système inconnu (phase 111).
    #[error("système « {name} » inconnu ; systèmes de ce programme : {known}")]
    UnknownSystem {
        /// Nom demandé.
        name: String,
        /// Noms connus.
        known: String,
    },

    /// Fréquence de tick hors limites.
    #[error("fréquence de tick {0} Hz invalide : attendu un nombre entre 1 et 1000")]
    InvalidTickRate(f64),
}
