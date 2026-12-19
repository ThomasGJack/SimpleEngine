//! Composant `Script` : relie une entité à un fichier `.luau`.

use bevy_ecs::component::Component;
use se_ecs::{ComponentRegistry, EcsError};
use serde::{Deserialize, Serialize};

/// Script exécuté pour l'entité : sa fonction `on_tick(self, dt)` est appelée chaque tick.
#[derive(Component, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Script {
    /// Chemin du script relatif au dossier des scripts (séparateur `/`), ex. `move.luau`.
    pub path: String,
}

impl Script {
    /// Script `path`.
    #[must_use]
    pub fn new(path: impl Into<String>) -> Self {
        Self { path: path.into() }
    }
}

/// Enregistre le composant `Script` (nom « Script ») dans le registre.
///
/// # Errors
/// [`EcsError::DuplicateName`] s'il est déjà enregistré.
pub fn register_script_component(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    registry.register::<Script>("Script")
}
