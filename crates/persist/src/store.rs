//! Interface commune des stockages de joueurs.

use crate::{PersistError, PlayerRecord};

/// Stockage synchrone des joueurs.
///
/// Les appels peuvent bloquer (réseau, disque) : la boucle du serveur passe par
/// [`crate::BatchSaver`], qui les exécute sur un fil dédié.
pub trait PlayerStore: Send + 'static {
    /// Charge le joueur au jeton `token`, `None` s'il est inconnu.
    ///
    /// # Errors
    /// Erreur d'accès au stockage.
    fn load(&mut self, token: &str) -> Result<Option<PlayerRecord>, PersistError>;

    /// Écrit plusieurs joueurs en une fois (insertion ou mise à jour), tout ou rien.
    ///
    /// # Errors
    /// Erreur d'accès au stockage ou enregistrement invalide ; rien n'est écrit.
    fn save_batch(&mut self, records: &[PlayerRecord]) -> Result<(), PersistError>;

    /// Écrit un joueur tout de suite (déconnexion).
    ///
    /// # Errors
    /// Voir [`PlayerStore::save_batch`].
    fn save_now(&mut self, record: &PlayerRecord) -> Result<(), PersistError> {
        self.save_batch(std::slice::from_ref(record))
    }

    /// Nombre de joueurs enregistrés.
    ///
    /// # Errors
    /// Erreur d'accès au stockage.
    fn count(&mut self) -> Result<u64, PersistError>;

    /// Supprime un joueur (RGPD, phase 41). Renvoie `true` s'il existait.
    ///
    /// # Errors
    /// Erreur d'accès au stockage, ou stockage qui ne sait pas supprimer.
    fn delete(&mut self, token: &str) -> Result<bool, PersistError> {
        Err(PersistError::InvalidRecord {
            token: token.to_owned(),
            reason: "ce stockage ne sait pas supprimer un joueur".to_owned(),
        })
    }
}
