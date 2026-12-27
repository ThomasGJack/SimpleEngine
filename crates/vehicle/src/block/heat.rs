//! Moteur froid ou chaud : il chauffe en tournant, refroidit une fois coupé, et cela s'entend
//! (ralenti accéléré, claquements, note plus basse).
//!
//! Le serveur seul tient la température ; elle part vers les joueurs par pas de 5 °C, quelques
//! octets toutes les dix secondes au plus. Un véhicule sans [`EngineHeat`] a un moteur chaud.

use serde::{Deserialize, Serialize};

use se_core::FixedStep;
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::world::World;

use crate::components::{Seats, VehicleAi, VehicleControls};
use crate::mechanics::{STOPPED, health_of};
use crate::state::{FLAG_ENGINE_OFF, VehicleState};

/// Température d'un moteur chaud (°C) : celle que tient son thermostat.
pub const HOT: f32 = 90.0;
/// Température à laquelle un moteur est considéré froid (°C).
pub const COLD: f32 = 20.0;
/// Pas des températures envoyées (°C).
const STEP: f32 = 5.0;
/// Chauffe : quatre minutes au ralenti, une et demie pied au plancher (s, constante de temps).
const WARMING: [f32; 2] = [160.0, 60.0];
/// Refroidissement, moteur coupé (s, constante de temps).
const COOLING: f32 = 2400.0;

/// Température du moteur, tenue par le serveur.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EngineHeat {
    /// Température (°C), par pas de 5.
    pub celsius: i16,
}

impl Default for EngineHeat {
    fn default() -> Self {
        Self::at(COLD)
    }
}

impl EngineHeat {
    /// Moteur à `celsius` degrés.
    #[must_use]
    pub fn at(celsius: f32) -> Self {
        let steps = (celsius.clamp(-40.0, 120.0) / STEP).round() * STEP;
        Self {
            celsius: steps as i16,
        }
    }

    /// 0 : froid, 1 : chaud.
    #[must_use]
    pub fn warmth(self) -> f32 {
        ((f32::from(self.celsius) - COLD) / (HOT - COLD)).clamp(0.0, 1.0)
    }
}

/// Température exacte, entre deux pas envoyés.
#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct Exact(f32);

/// Température après `dt` secondes ; `load` : pédale (0 à 1), `None` moteur coupé.
fn next(celsius: f32, load: Option<f32>, dt: f32) -> f32 {
    let (goal, slow) = match load {
        // Un peu au-dessus : la courbe atteint sa température au lieu de s'en approcher sans fin.
        Some(load) => (HOT + 4.0, WARMING[0] + (WARMING[1] - WARMING[0]) * load),
        None => (COLD, COOLING),
    };
    let new = goal + (celsius - goal) * (-dt / slow).exp();
    if load.is_some() {
        new.min(HOT.max(celsius))
    } else {
        new
    }
}

/// Chauffe ou refroidit chaque moteur qui porte [`EngineHeat`].
pub fn warm_engines(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let found: Vec<Entity> = world
        .query::<(Entity, &EngineHeat)>()
        .iter(world)
        .map(|(e, _)| e)
        .collect();
    for entity in found {
        let load = load_of(world, entity);
        let Some(shown) = world.get::<EngineHeat>(entity).copied() else {
            continue;
        };
        let own = f32::from(shown.celsius);
        // Une température écrite par un outil ou une partie rechargée l'emporte.
        let exact = world
            .get::<Exact>(entity)
            .map(|e| e.0)
            .filter(|e| (e - own).abs() <= STEP)
            .unwrap_or(own);
        let new = next(exact, load, dt);
        let mut e = world.entity_mut(entity);
        e.insert(Exact(new));
        // Un pas entier d'écart : la valeur envoyée ne tremble pas entre deux pas.
        if (new - own).abs() >= STEP - 0.01 || (new >= HOT && own < HOT) {
            e.insert(EngineHeat::at(new));
        }
    }
}

/// Pédale du moteur de `entity` (0 à 1), `None` s'il ne tourne pas.
fn load_of(world: &World, entity: Entity) -> Option<f32> {
    let state = world.get::<VehicleState>(entity);
    let driven = world.get::<VehicleAi>(entity).is_some()
        || world.get::<VehicleControls>(entity).is_some()
        || world
            .get::<Seats>(entity)
            .is_some_and(|s| s.driver().is_some())
        || world
            .get::<crate::VehicleMechanics>(entity)
            .is_some_and(|m| m.bench);
    let cut = world
        .get::<crate::VehicleEquipment>(entity)
        .is_some_and(|e| !e.engine)
        || state.is_some_and(|s| s.has(FLAG_ENGINE_OFF))
        || health_of(world, entity).has(STOPPED);
    (driven && !cut)
        .then(|| state.map_or(0.0, |s| s.car.gas.max(s.machine.gas.abs()).clamp(0.0, 1.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_engine_warms_in_minutes_and_cools_in_an_hour() {
        let after = |from: f32, load: Option<f32>, secs: u32| {
            (0..secs * 20).fold(from, |t, _| next(t, load, 0.05))
        };
        let idle = after(COLD, Some(0.0), 240);
        assert!((65.0..85.0).contains(&idle), "{idle}");
        assert_eq!(after(COLD, Some(1.0), 600), HOT);
        let parked = after(HOT, None, 600);
        assert!((60.0..80.0).contains(&parked), "{parked}");
        assert!(after(HOT, None, 4 * 3600) < 25.0);
        assert_eq!(EngineHeat::at(88.0).celsius, 90);
        assert_eq!(EngineHeat::at(90.0).warmth(), 1.0);
        assert_eq!(EngineHeat::default().warmth(), 0.0);
    }

    #[test]
    fn the_sent_temperature_moves_by_steps() {
        let mut world = World::new();
        let e = world
            .spawn((EngineHeat::default(), VehicleControls::default()))
            .id();
        let mut seen = vec![20];
        for _ in 0..20 * 600 {
            warm_engines(&mut world);
            let now = world.get::<EngineHeat>(e).unwrap().celsius;
            if now != *seen.last().unwrap() {
                seen.push(now);
            }
        }
        assert_eq!(*seen.last().unwrap(), 90, "{seen:?}");
        assert!(seen.windows(2).all(|w| w[1] - w[0] == 5), "{seen:?}");
    }
}
