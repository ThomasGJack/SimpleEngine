//! Erreurs lisibles (par un humain ou une IA) de `se_cine`.

use thiserror::Error;

/// Erreur de cinématique, de replay ou de vidéo.
#[derive(Debug, Error)]
pub enum CineError {
    /// Fichier JSON invalide.
    #[error("{file} : JSON invalide : {message}")]
    Parse {
        /// Fichier concerné.
        file: String,
        /// Détail.
        message: String,
    },
    /// Version de format non prise en charge.
    #[error("{file} : version {found} non prise en charge (version attendue : {expected})")]
    Version {
        /// Fichier concerné.
        file: String,
        /// Version lue.
        found: u32,
        /// Version gérée.
        expected: u32,
    },
    /// Entité visée introuvable.
    #[error("piste « {track} » : entité {target} introuvable ; entités nommées : {known}")]
    Target {
        /// Description de la piste.
        track: String,
        /// Cible demandée.
        target: String,
        /// Noms existants.
        known: String,
    },
    /// Champ ou valeur invalide.
    #[error("{0}")]
    Invalid(String),
    /// Erreur d'une commande appliquée.
    #[error(transparent)]
    Command(#[from] se_command::CommandError),
    /// Erreur d'encodage d'image.
    #[error("encodage d'image impossible : {0}")]
    Image(String),
    /// Erreur de rendu (fournie par l'application).
    #[error("rendu de l'image {frame} impossible : {message}")]
    Render {
        /// Numéro de l'image.
        frame: u32,
        /// Détail.
        message: String,
    },
}
