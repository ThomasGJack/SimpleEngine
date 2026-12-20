//! Composants de combat, dans l'ECS (jamais dans les scripts).

use bevy_ecs::component::Component;
use se_ecs::{ComponentRegistry, EcsError};
use serde::{Deserialize, Serialize};

/// Santé d'une entité. Morte à 0 : elle ne peut plus être touchée ni tirer.
/// `{"Health": {"current": 100.0, "max": 100.0}}`.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Health {
    /// Points de vie actuels.
    pub current: f32,
    /// Maximum.
    pub max: f32,
}

impl Health {
    /// Santé pleine.
    #[must_use]
    pub fn full(max: f32) -> Self {
        Self { current: max, max }
    }

    /// `true` si la santé est positive.
    #[must_use]
    pub fn alive(&self) -> bool {
        self.current > 0.0
    }
}

/// Arme portée par une entité : règles **vérifiées par le serveur** à chaque tir.
/// `{"Weapon": {"damage": 25.0, "range": 30.0, "cooldown_ticks": 4, "ammo": 30}}`.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Weapon {
    /// Dégâts par touche.
    pub damage: f32,
    /// Portée (m).
    pub range: f32,
    /// Ticks minimum entre deux tirs (cadence).
    pub cooldown_ticks: u32,
    /// Munitions restantes.
    pub ammo: u32,
    /// Tick du dernier tir accepté.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_fire_tick: Option<u32>,
}

impl Default for Weapon {
    fn default() -> Self {
        Self {
            damage: 25.0,
            range: 30.0,
            cooldown_ticks: 4,
            ammo: 1000,
            last_fire_tick: None,
        }
    }
}

/// Enregistre `Health` et `Weapon` dans le registre (scènes, `set_component` MCP, réplication).
///
/// # Errors
/// Nom déjà enregistré.
pub fn register_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    registry.register::<Health>("Health")?;
    registry.register::<Weapon>("Weapon")
}
