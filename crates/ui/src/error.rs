use std::path::PathBuf;

/// Erreurs de l'UI en jeu, lisibles par un humain comme par une IA.
#[derive(Debug, thiserror::Error)]
pub enum UiError {
    /// Police absente ou illisible.
    #[error("police « {path} » illisible : {reason} (formats : .ttf, .otf)")]
    Font { path: PathBuf, reason: String },
    /// Widget inconnu (supprimé ou d'un autre arbre).
    #[error("widget {id} introuvable ; widgets existants : {existing}")]
    UnknownWidget { id: String, existing: String },
    /// Identifiant de widget inconnu.
    #[error("widget « {key} » introuvable ; widgets de l'écran : {existing}")]
    UnknownKey { key: String, existing: String },
    /// Valeur du mauvais type ou hors des options.
    #[error("valeur {got} refusée pour « {key} » : attendu {expected}")]
    BadValue {
        key: String,
        expected: String,
        got: String,
    },
    /// Fichier `.seui` illisible ou invalide.
    #[error("écran d'UI « {path} » invalide : {reason}")]
    Screen { path: String, reason: String },
    /// Écran inconnu.
    #[error("écran « {name} » introuvable ; écrans disponibles : {existing}")]
    UnknownScreen { name: String, existing: String },
    /// Erreur interne de taffy.
    #[error("mise en page taffy : {0}")]
    Layout(String),
    /// Réglages d'accessibilité invalides (valeur hors bornes, TOML illisible…).
    #[error("réglages d'accessibilité : {0}")]
    Accessibility(String),
    /// Thème invalide (`ui/theme.toml`).
    #[error("thème de l'interface : {0}")]
    Theme(String),
    /// Erreur de rendu (texture).
    #[cfg(feature = "render")]
    #[error(transparent)]
    Render(#[from] se_render::RenderError),
}
