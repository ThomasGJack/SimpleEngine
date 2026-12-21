//! Erreurs des mods : chacune nomme le mod, le fichier et ce qui est attendu.

use std::path::Path;

/// Erreur de `se_mods`.
#[derive(Debug, thiserror::Error)]
pub enum ModError {
    /// Fichier illisible ou impossible à écrire.
    #[error("« {path} » : {reason}")]
    Io {
        /// Fichier concerné.
        path: String,
        /// Erreur système.
        reason: String,
    },
    /// Manifeste `mod.toml` invalide.
    #[error("mod « {id} » ({path}) : {reason}")]
    Manifest {
        /// Mod (ou dossier si l'id est illisible).
        id: String,
        /// Fichier.
        path: String,
        /// Ce qui ne va pas.
        reason: String,
    },
    /// Mod refusé par les règles du jeu (asset non remplaçable, composant fermé…).
    #[error("mod « {id} » refusé : {reason}")]
    Refused {
        /// Mod.
        id: String,
        /// Raison lisible.
        reason: String,
    },
    /// Dépendances impossibles à satisfaire.
    #[error("dépendances : {0}")]
    Dependencies(String),
    /// Patch invalide ou impossible à appliquer.
    #[error("mod « {id} », patch « {file} » : {reason}")]
    Patch {
        /// Mod.
        id: String,
        /// Fichier de patch.
        file: String,
        /// Raison.
        reason: String,
    },
    /// Deux mods sans lien de dépendance modifient la même clé.
    #[error(
        "conflit entre « {first} » et « {second} » sur « {file} » {pointer} : ajoutez une dépendance entre eux ou un patch de compatibilité"
    )]
    Conflict {
        /// Premier mod.
        first: String,
        /// Second mod.
        second: String,
        /// Fichier patché.
        file: String,
        /// Clé (pointeur JSON).
        pointer: String,
    },
    /// Signature ou empreinte fausse.
    #[error("mod « {id} » : {reason}")]
    Signature {
        /// Mod.
        id: String,
        /// Raison.
        reason: String,
    },
}

impl ModError {
    pub(crate) fn io(path: &Path, e: &dyn std::fmt::Display) -> Self {
        Self::Io {
            path: path.display().to_string(),
            reason: e.to_string(),
        }
    }
}
