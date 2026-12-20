//! Erreurs du pipeline d'assets, lisibles par un humain comme par une IA.

use std::path::Path;

/// Erreurs de `se_assetpipe`.
#[derive(Debug, thiserror::Error)]
pub enum PipeError {
    /// Lecture ou écriture impossible.
    #[error("fichier « {path} » : {reason}")]
    Io {
        /// Fichier concerné.
        path: String,
        /// Erreur système.
        reason: String,
    },
    /// Élément introuvable.
    #[error("{what} introuvable : « {path} » ; {hint}")]
    Missing {
        /// Ce qui manque.
        what: String,
        /// Chemin demandé.
        path: String,
        /// Ce qui existe / quoi faire.
        hint: String,
    },
    /// Donnée invalide.
    #[error("{what} : {reason}")]
    Invalid {
        /// Fichier ou étape concernée.
        what: String,
        /// Explication.
        reason: String,
    },
    /// Outil externe absent (Blender pour le FBX).
    #[error("{tool} introuvable : {hint}")]
    ToolMissing {
        /// Outil.
        tool: String,
        /// Comment l'installer ou l'indiquer.
        hint: String,
    },
}

impl PipeError {
    /// Erreur d'entrée/sortie sur `path`.
    #[must_use]
    pub fn io(path: &Path, err: &std::io::Error) -> Self {
        Self::Io {
            path: path.display().to_string(),
            reason: err.to_string(),
        }
    }
}
