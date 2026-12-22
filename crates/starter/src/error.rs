//! Erreurs de création et d'ouverture de projet.

use std::path::PathBuf;

/// Ce qui empêche de créer, copier ou lister un projet.
#[derive(Debug, thiserror::Error)]
pub enum StarterError {
    /// Nom vide ou sans caractère utilisable.
    #[error("nom de projet « {0} » invalide : il faut au moins une lettre ou un chiffre")]
    BadName(String),
    /// Modèle inconnu.
    #[error("modèle « {name} » inconnu ; modèles disponibles : {known}")]
    UnknownTemplate {
        /// Nom demandé.
        name: String,
        /// Modèles existants.
        known: String,
    },
    /// Fichiers du modèle impossibles à calculer.
    #[error("modèle impossible à préparer : {0}")]
    Generate(String),
    /// Jeu solo impossible à passer en ligne.
    #[error("{0}")]
    Online(String),
    /// Exemple inconnu.
    #[error("exemple « {name} » introuvable ; exemples disponibles : {known}")]
    UnknownExample {
        /// Nom demandé.
        name: String,
        /// Exemples existants.
        known: String,
    },
    /// Le dossier du projet contient déjà des fichiers.
    #[error(
        "le dossier « {} » existe déjà et n'est pas vide : choisis un autre nom ou un autre dossier",
        .0.display()
    )]
    AlreadyExists(PathBuf),
    /// Dossier parent incomplet : le projet irait là où le programme a été lancé.
    #[error(
        "« {} » n'est pas un chemin complet : choisis un dossier avec « Parcourir », ou écris son chemin entier",
        .0.display()
    )]
    RelativeFolder(PathBuf),
    /// Pas de `.seproj` dans le dossier.
    #[error("aucun fichier .seproj dans « {} » : ce dossier n'est pas un projet SimpleEngine", .0.display())]
    NotAProject(PathBuf),
    /// `.seproj` ou liste illisible.
    #[error("« {} » illisible : {reason}", path.display())]
    Unreadable {
        /// Fichier.
        path: PathBuf,
        /// Détail.
        reason: String,
    },
    /// Lecture ou écriture impossible.
    #[error("« {} » : {source}", path.display())]
    Io {
        /// Fichier ou dossier.
        path: PathBuf,
        /// Cause.
        source: std::io::Error,
    },
}

impl StarterError {
    pub(crate) fn io(path: impl Into<PathBuf>) -> impl FnOnce(std::io::Error) -> Self {
        let path = path.into();
        move |source| Self::Io { path, source }
    }
}
