//! Erreurs lisibles (par un humain comme par une IA) : ce qui manque et ce qui existe.

use thiserror::Error;

/// Erreur des cerveaux.
#[derive(Debug, Error)]
pub enum BrainError {
    /// Fichier illisible ou inaccessible.
    #[error("cerveau « {path} » : lecture impossible ({source})")]
    Io {
        /// Fichier concerné.
        path: String,
        /// Cause.
        source: std::io::Error,
    },
    /// `.sebrain` mal formé (TOML).
    #[error("cerveau « {path} » : TOML invalide : {message}")]
    Parse {
        /// Fichier concerné.
        path: String,
        /// Détail.
        message: String,
    },
    /// Description incohérente (sens, actions, couches…).
    #[error("cerveau « {name} » : {message}")]
    Invalid {
        /// Nom du cerveau.
        name: String,
        /// Détail, avec ce qui est permis.
        message: String,
    },
    /// Poids modifiés ou abîmés depuis l'export.
    #[error(
        "cerveau « {path} » refusé : les poids ne correspondent pas à l'empreinte du .sebrain (attendu {expected}, trouvé {found}). Le fichier a été modifié à la main ou abîmé : ré-exportez le cerveau (brain_create ou entraînement)."
    )]
    HashMismatch {
        /// Fichier de poids.
        path: String,
        /// Empreinte écrite dans le `.sebrain`.
        expected: String,
        /// Empreinte réelle.
        found: String,
    },
    /// Poids de forme différente de l'architecture décrite.
    #[error("cerveau « {path} » refusé : {message}")]
    Shape {
        /// Fichier de poids.
        path: String,
        /// Détail.
        message: String,
    },
    /// Cerveau absent de la bibliothèque.
    #[error("cerveau « {name} » introuvable ; cerveaux chargés : {known}")]
    NotFound {
        /// Nom demandé.
        name: String,
        /// Cerveaux connus.
        known: String,
    },
}

/// Résultat des cerveaux.
pub type BrainResult<T> = Result<T, BrainError>;

/// Liste lisible (« aucun » si vide).
pub(crate) fn list_or_none<I, S>(items: I) -> String
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let v: Vec<String> = items.into_iter().map(|s| s.as_ref().to_owned()).collect();
    if v.is_empty() {
        "aucun".to_owned()
    } else {
        v.join(", ")
    }
}
