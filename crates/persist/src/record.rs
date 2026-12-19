//! Enregistrement persistant d'un joueur.

use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::PersistError;

/// Ce qui est conservé d'un joueur entre deux connexions ou deux démarrages du serveur.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayerRecord {
    /// Jeton de session (clé primaire, sert à la reconnexion automatique).
    pub token: String,
    /// Nom affiché.
    pub name: String,
    /// Dernière position connue, en mètres.
    pub position: Vec2,
    /// Composants persistés supplémentaires (objet JSON `{"Vie": {...}}`), `null` si aucun.
    pub data: serde_json::Value,
    /// Dernière modification, en millisecondes depuis l'époque Unix.
    pub updated_at: i64,
}

impl PlayerRecord {
    /// Nouvel enregistrement daté de maintenant, sans données supplémentaires.
    #[must_use]
    pub fn new(token: impl Into<String>, name: impl Into<String>, position: Vec2) -> Self {
        Self {
            token: token.into(),
            name: name.into(),
            position,
            data: serde_json::Value::Null,
            updated_at: now_millis(),
        }
    }

    /// Vérifie que l'enregistrement peut être écrit.
    ///
    /// # Errors
    /// [`PersistError::InvalidRecord`] si le jeton est vide ou la position non finie.
    pub fn validate(&self) -> Result<(), PersistError> {
        let invalid = |reason: &str| PersistError::InvalidRecord {
            token: self.token.clone(),
            reason: reason.to_owned(),
        };
        if self.token.trim().is_empty() {
            return Err(invalid("jeton vide"));
        }
        if !self.position.is_finite() {
            return Err(invalid(&format!(
                "position non finie ({}, {})",
                self.position.x, self.position.y
            )));
        }
        Ok(())
    }
}

/// Heure actuelle en millisecondes depuis l'époque Unix (0 si l'horloge est avant 1970).
#[must_use]
pub fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}
