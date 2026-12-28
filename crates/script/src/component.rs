//! Composant `Script` : relie une entité à un fichier `.luau`.

use se_ecs::component::Component;
use se_ecs::{ComponentRegistry, EcsError};
use serde::{Deserialize, Serialize};

/// Script exécuté pour l'entité : sa fonction `on_tick(self, dt)` est appelée chaque tick.
///
/// Un objet peut porter plusieurs scripts, dans l'ordre : `path`, puis ceux de `more`. Chacun a
/// ses minuteries et ses abonnements ; tous partagent les données de l'objet ([`Data`]).
#[derive(Component, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Script {
    /// Chemin du script relatif au dossier des scripts (séparateur `/`), ex. `move.luau`.
    pub path: String,
    /// Autres scripts du même objet, appelés après le premier, dans cet ordre.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more: Vec<String>,
}

impl Script {
    /// Script `path`.
    #[must_use]
    pub fn new(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            more: Vec::new(),
        }
    }

    /// Tous les scripts de l'objet, dans l'ordre d'appel, sans vide ni doublon.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        let all = || std::iter::once(&self.path).chain(&self.more);
        all()
            .enumerate()
            .filter(move |(i, p)| !p.is_empty() && !all().take(*i).any(|q| q == *p))
            .map(|(_, p)| p.as_str())
    }
}

/// Données de jeu libres d'une entité (vitesse, score, état…), en JSON.
///
/// C'est là que les scripts rangent leur état : il vit dans l'ECS, survit au rechargement
/// des scripts et se sauvegarde avec la scène. Ex. `{"vx": 4, "vy": 2}`.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Data(pub serde_json::Map<String, serde_json::Value>);

/// Enregistre les composants des scripts dans le registre : `Script`, `Data`, `ScriptState`
/// (abonnements et minuteries), `Zone` et `Player` (phase 135).
///
/// # Errors
/// [`EcsError::DuplicateName`] s'ils sont déjà enregistrés.
pub fn register_script_component(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    registry.register::<Script>("Script")?;
    registry.register::<Data>("Data")?;
    registry.register::<crate::ScriptState>("ScriptState")?;
    registry.register::<crate::Zone>("Zone")?;
    registry.register::<crate::Player>("Player")
}
