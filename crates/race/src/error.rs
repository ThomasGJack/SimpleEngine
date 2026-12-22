//! Erreurs de `se_race`.

/// Erreurs des jeux de voiture.
#[derive(Debug, thiserror::Error)]
pub enum RaceError {
    /// Tracé impossible (trop court, trop serré, qui se croise).
    #[error("circuit : {0}")]
    Track(String),
    /// Réglage hors limites.
    #[error("jeu de voiture : {0}")]
    Settings(String),
    /// Composant refusé par le registre.
    #[error("jeu de voiture : {0}")]
    Ecs(#[from] se_ecs::EcsError),
    /// Fichier impossible à lire ou à écrire.
    #[error("jeu de voiture : « {path} » : {reason}")]
    Io {
        /// Chemin.
        path: String,
        /// Raison.
        reason: String,
    },
}
