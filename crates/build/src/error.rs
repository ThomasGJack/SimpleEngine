//! Erreurs du build, lisibles par une IA : ce qui manque et ce qui existe.

use std::path::Path;

/// Erreur de build ou de montage d'archive.
#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    /// Fichier projet invalide.
    #[error("projet « {path} » invalide : {reason}")]
    Project {
        /// Fichier concerné.
        path: String,
        /// Explication.
        reason: String,
    },
    /// Élément introuvable.
    #[error("{what} introuvable : « {path} » ; {hint}")]
    Missing {
        /// Ce qui manque.
        what: String,
        /// Chemin cherché.
        path: String,
        /// Ce qui existe / quoi faire.
        hint: String,
    },
    /// Archive `.sepak` illisible ou impossible à écrire.
    #[error("archive « {path} » : {reason}")]
    Pak {
        /// Archive concernée.
        path: String,
        /// Explication.
        reason: String,
    },
    /// Compilation du runtime échouée.
    #[error("compilation du runtime : {reason}")]
    Compile {
        /// Explication.
        reason: String,
    },
    /// Signature d'une application Android impossible.
    #[error("signature de l'application : {reason}")]
    Signature {
        /// Explication.
        reason: String,
    },
    /// L'exécutable contient des chemins de la machine qui l'a compilé.
    #[error(
        "« {path} » contient {count} chemin(s) personnel(s) de cette machine, il n'est pas \
         distribuable :\n  {examples}\nLe compiler avec sebuild (ou « sebuild --cargo build … »), \
         qui les remplace"
    )]
    PrivatePath {
        /// Exécutable relu.
        path: String,
        /// Nombre de chemins différents.
        count: usize,
        /// Premiers chemins trouvés.
        examples: String,
    },
    /// Dossier de sortie non vide et pas créé par `sebuild`.
    #[error(
        "le dossier de sortie « {path} » n'est pas vide et ne vient pas de sebuild ; \
         choisir un dossier vide ou inexistant (rien n'a été supprimé)"
    )]
    OutDirNotEmpty {
        /// Dossier concerné.
        path: String,
    },
    /// Erreur d'entrée/sortie.
    #[error("« {path} » : {reason}")]
    Io {
        /// Fichier concerné.
        path: String,
        /// Message du système.
        reason: String,
    },
}

impl BuildError {
    pub(crate) fn io(path: &Path, err: &std::io::Error) -> Self {
        Self::Io {
            path: path.display().to_string(),
            reason: err.to_string(),
        }
    }
}
