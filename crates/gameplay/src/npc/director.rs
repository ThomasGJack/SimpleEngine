//! Directeur IA : mesure la tension (évènements de combat, morts, échecs) et déclenche des
//! évènements de données (`director_events`) pour garder un rythme — calme après l'orage,
//! surprise quand tout dort.

use std::collections::BTreeMap;

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

use crate::tx::GameComponent;

/// Évènement que le directeur peut déclencher.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectorEventDef {
    /// Identifiant.
    pub id: String,
    /// Tension maximale pour se déclencher (0 à 100).
    #[serde(default = "hundred")]
    pub max_tension: f32,
    /// Tension minimale.
    #[serde(default)]
    pub min_tension: f32,
    /// Poids du tirage.
    #[serde(default = "one")]
    pub weight: f32,
    /// Délai minimal entre deux occurrences (s de jeu).
    #[serde(default = "minute")]
    pub cooldown: f32,
    /// Tension ajoutée quand il se déclenche.
    #[serde(default)]
    pub tension: f32,
    /// Variable posée sur les PNJ d'un cerveau : `{"brain": "garde", "var": "alerte", "value": 100}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub npc_var: Option<NpcVarEffect>,
}

/// Effet d'un évènement sur des PNJ.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NpcVarEffect {
    /// Cerveau visé.
    pub brain: String,
    /// Variable.
    pub var: String,
    /// Valeur posée.
    pub value: f32,
}

fn hundred() -> f32 {
    100.0
}
fn one() -> f32 {
    1.0
}
fn minute() -> f32 {
    60.0
}

/// État du directeur (entité unique « Director »).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Director {
    /// Tension (0 à 100), retombe de 1 par seconde.
    pub tension: f32,
    /// Dernier évènement de jeu lu.
    pub cursor: u64,
    /// Secondes avant la prochaine décision.
    pub next_decision: f32,
    /// Tick du dernier déclenchement par évènement.
    pub last_fired: BTreeMap<String, u64>,
    /// Déclenchements.
    pub fired: u64,
    /// Coupé ?
    pub paused: bool,
    /// Hasard (graine).
    pub seed: u64,
}

impl GameComponent for Director {
    const NAME: &'static str = "Director";
}

/// Tension apportée par un genre d'évènement de jeu.
#[must_use]
pub fn tension_of(kind: &str) -> f32 {
    match kind {
        "killed" => 2.0,
        "player_down" => 8.0,
        "wipe" | "died" => 20.0,
        "arrested" | "fined" => 3.0,
        "emergency_call" => 4.0,
        "interaction" => 0.0,
        _ => 0.0,
    }
}
