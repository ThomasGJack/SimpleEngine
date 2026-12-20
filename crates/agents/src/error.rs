//! Erreurs de `se_agents`, lisibles par une IA (ce qui manque, ce qui existe).

use thiserror::Error;

/// Erreur d'un agent, d'une branche, d'une session ou de la passerelle.
#[derive(Debug, Error)]
pub enum AgentError {
    /// Lecture ou écriture d'un fichier.
    #[error("fichier « {path} » : {message}")]
    Io {
        /// Chemin concerné.
        path: String,
        /// Détail.
        message: String,
    },
    /// Fichier de données invalide (JSON / TOML).
    #[error("format invalide dans « {path} » : {message}")]
    Format {
        /// Chemin concerné.
        path: String,
        /// Détail.
        message: String,
    },
    /// Branche de scène inconnue.
    #[error("branche « {name} » introuvable ; branches existantes : {existing}")]
    UnknownBranch {
        /// Nom demandé.
        name: String,
        /// Branches disponibles.
        existing: String,
    },
    /// Nom de branche, d'agent ou de serveur refusé.
    #[error("nom « {name} » refusé : {reason}")]
    InvalidName {
        /// Nom fourni.
        name: String,
        /// Raison.
        reason: String,
    },
    /// Fusion de branches impossible sans arbitrage.
    #[error("fusion de « {theirs} » dans « {ours} » : {count} conflit(s) : {details}")]
    MergeConflict {
        /// Branche cible.
        ours: String,
        /// Branche fusionnée.
        theirs: String,
        /// Nombre de conflits.
        count: usize,
        /// Entités en conflit.
        details: String,
    },
    /// Erreur du fournisseur de modèle (LLM).
    #[error("fournisseur « {provider} » : {message}")]
    Provider {
        /// Nom du fournisseur.
        provider: String,
        /// Détail.
        message: String,
    },
    /// Budget de tokens ou de coût dépassé.
    #[error("budget dépassé pour « {agent} » : {message}")]
    Budget {
        /// Agent arrêté.
        agent: String,
        /// Détail (consommé / limite).
        message: String,
    },
    /// Erreur de la passerelle MCP ou d'un serveur de la flotte.
    #[error("passerelle MCP : {0}")]
    Gateway(String),
}

impl AgentError {
    pub(crate) fn io(path: impl AsRef<std::path::Path>, e: &std::io::Error) -> Self {
        Self::Io {
            path: path.as_ref().display().to_string(),
            message: e.to_string(),
        }
    }

    pub(crate) fn format(path: impl AsRef<std::path::Path>, e: impl std::fmt::Display) -> Self {
        Self::Format {
            path: path.as_ref().display().to_string(),
            message: e.to_string(),
        }
    }
}
