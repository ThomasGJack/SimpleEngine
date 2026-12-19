//! Erreurs du streaming d'assets, lisibles par un humain comme par une IA.

use thiserror::Error;

/// Erreur du crate `se_assets`.
#[derive(Debug, Error)]
pub enum AssetError {
    /// Lecture ou écriture de fichier impossible.
    #[error("fichier « {path} » : {message}")]
    Io {
        /// Chemin concerné.
        path: String,
        /// Message du système.
        message: String,
    },
    /// Manifeste illisible ou invalide.
    #[error("manifeste « {path} » invalide : {message}")]
    Manifest {
        /// Chemin ou URL du manifeste.
        path: String,
        /// Détail.
        message: String,
    },
    /// Version de manifeste non prise en charge.
    #[error("manifeste « {path} » : version {found} non prise en charge (attendue : {expected})")]
    Version {
        /// Chemin ou URL du manifeste.
        path: String,
        /// Version trouvée.
        found: u32,
        /// Version attendue.
        expected: u32,
    },
    /// Contenu téléchargé dont le hash ne correspond pas au manifeste.
    #[error("asset « {path} » corrompu : hash attendu {expected}, reçu {found}")]
    HashMismatch {
        /// Chemin de l'asset.
        path: String,
        /// Hash du manifeste.
        expected: String,
        /// Hash du contenu reçu.
        found: String,
    },
    /// Requête HTTP échouée.
    #[error("requête HTTP « {url} » échouée : {message}")]
    Http {
        /// URL demandée.
        url: String,
        /// Détail.
        message: String,
    },
    /// Serveur HTTP impossible à démarrer.
    #[error("serveur d'assets impossible à démarrer sur {addr} : {message}")]
    Server {
        /// Adresse demandée.
        addr: String,
        /// Détail.
        message: String,
    },
    /// Zone inconnue du manifeste.
    #[error("zone « {zone} » inconnue ; zones du manifeste : {known}")]
    UnknownZone {
        /// Zone demandée.
        zone: String,
        /// Zones existantes.
        known: String,
    },
}

impl AssetError {
    pub(crate) fn io(path: &std::path::Path, err: &std::io::Error) -> Self {
        Self::Io {
            path: path.display().to_string(),
            message: err.to_string(),
        }
    }
}
