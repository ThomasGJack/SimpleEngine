//! Erreurs de `se_debug`.

/// Erreur des outils de debug.
#[derive(Debug, thiserror::Error)]
pub enum DebugError {
    /// Erreur d'entrée/sortie.
    #[error("« {path} » : {reason}")]
    Io {
        /// Fichier concerné.
        path: String,
        /// Message du système.
        reason: String,
    },
    /// Fichier JSON invalide.
    #[error("« {path} » : JSON invalide ({reason})")]
    Json {
        /// Fichier concerné.
        path: String,
        /// Détail.
        reason: String,
    },
    /// Version de fichier non prise en charge.
    #[error("« {path} » : version {found} non prise en charge (version attendue : {expected})")]
    Version {
        /// Fichier concerné.
        path: String,
        /// Version lue.
        found: u32,
        /// Version gérée.
        expected: u32,
    },
    /// Image illisible.
    #[error("image « {what} » illisible : {reason}")]
    Image {
        /// Image concernée.
        what: String,
        /// Détail.
        reason: String,
    },
    /// Tailles d'image différentes.
    #[error(
        "tailles différentes : référence {ref_w}×{ref_h}, image {w}×{h} ; recapturer la \
         référence (golden_capture) ou demander la même taille"
    )]
    SizeMismatch {
        /// Largeur de la référence.
        ref_w: u32,
        /// Hauteur de la référence.
        ref_h: u32,
        /// Largeur de l'image.
        w: u32,
        /// Hauteur de l'image.
        h: u32,
    },
    /// Élément introuvable (rapport de crash, métrique…).
    #[error("{what} « {name} » introuvable ; disponibles : {available}")]
    NotFound {
        /// Type d'élément.
        what: &'static str,
        /// Nom demandé.
        name: String,
        /// Liste de ce qui existe.
        available: String,
    },
    /// Nom refusé.
    #[error("nom « {0} » refusé : lettres, chiffres, « . », « - », « _ » seulement, sans dossier")]
    BadName(String),
    /// Aucune donnée mesurée.
    #[error("{0}")]
    Empty(String),
}

impl DebugError {
    pub(crate) fn io(path: &std::path::Path, err: &std::io::Error) -> Self {
        Self::Io {
            path: path.display().to_string(),
            reason: err.to_string(),
        }
    }

    pub(crate) fn json(path: &std::path::Path, err: &serde_json::Error) -> Self {
        Self::Json {
            path: path.display().to_string(),
            reason: err.to_string(),
        }
    }
}

/// Liste lisible (« aucun » si vide).
pub(crate) fn list_or_none(items: &[String]) -> String {
    if items.is_empty() {
        "aucun".to_owned()
    } else {
        items.join(", ")
    }
}

/// Nom de fichier sûr (pas de dossier, pas de « .. »).
pub(crate) fn check_name(name: &str) -> Result<(), DebugError> {
    let ok = !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if ok {
        Ok(())
    } else {
        Err(DebugError::BadName(name.to_owned()))
    }
}
