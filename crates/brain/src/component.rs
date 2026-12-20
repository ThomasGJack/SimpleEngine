//! Composants ECS des cerveaux. L'état (mémoire, sorties, valeurs lues) vit ici, jamais
//! dans le réseau ni dans Luau : un cerveau peut être rechargé à tout moment.

use std::collections::BTreeMap;

use bevy_ecs::component::Component;
use se_ecs::{ComponentRegistry, EcsError};
use serde::{Deserialize, Serialize};

fn yes() -> bool {
    true
}

/// PNJ piloté par un cerveau (avec un `Transform3d` et un `EntityId`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Brain {
    /// Chemin du `.sebrain`, relatif à la racine du projet.
    pub brain: String,
    /// Décide (true) ou reste en pause.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Mémoire récurrente (cerveaux `gru`), écrite par le moteur.
    pub memory: Vec<f32>,
    /// Tick de la dernière décision (écrit par le moteur).
    pub last_tick: u64,
    /// Décisions prises depuis la création (écrit par le moteur).
    pub decisions: u64,
}

impl Default for Brain {
    fn default() -> Self {
        Self {
            brain: String::new(),
            enabled: true,
            memory: Vec::new(),
            last_tick: 0,
            decisions: 0,
        }
    }
}

impl Brain {
    /// Cerveau `path`.
    #[must_use]
    pub fn new(path: impl Into<String>) -> Self {
        Self {
            brain: path.into(),
            ..Self::default()
        }
    }
}

/// Dernière décision d'un cerveau, lisible par Luau (`brain.decide`), MCP et les systèmes.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BrainOutput {
    /// Choix discrets : `move_to` (cible), et chaque action `choice`.
    pub choices: BTreeMap<String, String>,
    /// Valeurs : `speed`, actions `value`, et `flag` (1 ou 0).
    pub values: BTreeMap<String, f32>,
    /// Tick de la décision.
    pub tick: u64,
}

/// Valeurs nommées lues par le sens `var` (faim, santé…), écrites par le gameplay ou Luau.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BrainVars {
    /// Valeurs.
    pub values: BTreeMap<String, f32>,
}

/// Déplacement décidé par une action `steer`, appliqué à chaque tick par
/// [`crate::brain_move`] (collisions contre le navmesh, glissement le long des murs).
#[derive(Component, Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BrainMotor {
    /// Vitesse voulue (x, z) en m/s.
    pub velocity: [f32; 2],
    /// Ticks où le déplacement a été bloqué (mur, joueur), cumulés.
    pub blocked: u32,
}

/// Marque un joueur (ou une caméra) : sert au niveau de détail et au sens `nearby`.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BrainFocus;

/// Enregistre les composants des cerveaux (sans effet s'ils le sont déjà).
///
/// # Errors
/// Conflit de nom dans le registre.
pub fn register_brain_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if !registry.contains("Brain") {
        registry.register::<Brain>("Brain")?;
    }
    if !registry.contains("BrainOutput") {
        registry.register::<BrainOutput>("BrainOutput")?;
    }
    if !registry.contains("BrainVars") {
        registry.register::<BrainVars>("BrainVars")?;
    }
    if !registry.contains("BrainMotor") {
        registry.register::<BrainMotor>("BrainMotor")?;
    }
    if !registry.contains("BrainFocus") {
        registry.register::<BrainFocus>("BrainFocus")?;
    }
    Ok(())
}
