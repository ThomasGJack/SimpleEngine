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
    /// Erreur interne de taffy.
    #[error("mise en page taffy : {0}")]
    Layout(String),
    /// Réglages d'accessibilité invalides (valeur hors bornes, TOML illisible…).
    #[error("réglages d'accessibilité : {0}")]
    Accessibility(String),
    /// Erreur de rendu (texture).
    #[error(transparent)]
    Render(#[from] se_render::RenderError),
}
