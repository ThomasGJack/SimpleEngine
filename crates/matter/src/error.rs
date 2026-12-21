use thiserror::Error;

/// Erreur de la bibliothèque de matériaux : dit ce qui manque et ce qui existe.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MatterError {
    /// Matériau inconnu.
    #[error(
        "matériau « {name} » introuvable ; proches : {close} ({count} matériaux, outil matter_list)"
    )]
    UnknownMaterial {
        /// Nom demandé.
        name: String,
        /// Noms les plus proches.
        close: String,
        /// Nombre de matériaux connus.
        count: usize,
    },
    /// Élément inconnu.
    #[error(
        "élément « {0} » introuvable : symbole (Fe), nom (fer, iron) ou numéro atomique de 1 à 118"
    )]
    UnknownElement(String),
    /// Finition inconnue.
    #[error("finition « {name} » inconnue ; possibles : {known}")]
    UnknownFinish {
        /// Nom demandé.
        name: String,
        /// Finitions existantes.
        known: String,
    },
    /// Finition impossible pour ce matériau.
    #[error(
        "la finition « {finish} » ne va pas à « {material} » : seul le fer et les aciers non inoxydables rouillent"
    )]
    FinishRefused {
        /// Finition.
        finish: String,
        /// Matériau.
        material: String,
    },
    /// Propriété nécessaire mais jamais mesurée.
    #[error("{property} de « {material} » : inconnue, aucune mesure dans la bibliothèque")]
    Unknown {
        /// Matériau.
        material: String,
        /// Propriété manquante.
        property: String,
    },
    /// Fichier de données invalide.
    #[error("{file} : {message}")]
    Data {
        /// Fichier fautif.
        file: String,
        /// Ce qui ne va pas.
        message: String,
    },
}

impl MatterError {
    pub(crate) fn data(file: &str, message: impl Into<String>) -> Self {
        Self::Data {
            file: file.to_owned(),
            message: message.into(),
        }
    }
}
