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
    /// Un objet solide ne peut pas être fait d'un liquide ou d'un gaz.
    #[error(
        "« {0} » n'est pas solide : versez un liquide dans une cuve (liquid_tank) ou une étendue (liquid_surface)"
    )]
    NotSolid(String),
    /// Un liquide est attendu.
    #[error("« {0} » n'est pas un liquide ; liste : matter_list avec family = \"liquid\"")]
    NotLiquid(String),
    /// Un gaz est attendu.
    #[error("« {0} » n'est pas un gaz ; liste : matter_list avec family = \"gas\"")]
    NotGas(String),
    /// Pression impossible pour ce gaz.
    #[error("pression impossible : {0}")]
    Pressure(String),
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
