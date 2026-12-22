//! Même ciel dans toutes les zones d'un monde : heure, météo, saison, climat et ciel vivant.
//!
//! Chaque zone calcule son environnement seule, sans échange. Celle où il change (un outil, un
//! script, l'éditeur) publie le sien avec un numéro de révision de plus ; les autres le
//! reprennent. À révision égale, la première zone de la carte l'emporte : au départ, c'est donc
//! la sienne qui vaut partout. Les instances (donjons…) gardent leur propre environnement.

use std::cmp::Reverse;
use std::collections::HashSet;

use bevy_ecs::entity::Entity;
use bevy_ecs::query::With;
use bevy_ecs::world::World;
use se_ecs::{Climate, Environment, IdAllocator, LivingSky, Name};
use se_net::{EnvironmentWatch, environment_of, write_environment};
use serde::{Deserialize, Serialize};

/// Ticks entre deux rappels de la zone dont vient l'environnement.
const REMIND_TICKS: u32 = 100;

/// Environnement d'une zone, envoyé aux autres.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZoneWeather {
    /// Numéro du changement : le plus grand l'emporte.
    pub revision: u64,
    /// Zone (indice dans la carte) où il a eu lieu.
    pub origin: usize,
    /// Heure, météo, saison, vent.
    pub environment: Environment,
    /// Ciel vivant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sky: Option<Box<LivingSky>>,
    /// Climat dont se déduit la météo de chaque jour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub climate: Option<Box<Climate>>,
}

fn climate_of(world: &mut World) -> Option<Box<Climate>> {
    world
        .query_filtered::<&Climate, With<Environment>>()
        .iter(world)
        .next()
        .cloned()
        .map(Box::new)
}

/// Le climat a-t-il été réglé autrement ? La neige et la date calculées ne comptent pas.
fn other_climate(a: Option<&Climate>, b: Option<&Climate>) -> bool {
    let settings = |c: &Climate| Climate {
        snowpack: se_ecs::Snowpack::default(),
        runoff: 0.0,
        day: 0,
        ..c.clone()
    };
    a.map(settings) != b.map(settings)
}

/// Accord d'une zone avec les autres sur l'environnement.
#[derive(Debug, Default)]
pub(crate) struct WeatherLink {
    revision: u64,
    origin: usize,
    /// Dernier environnement convenu, tenu à l'heure.
    agreed: Option<(EnvironmentWatch, Option<Box<Climate>>)>,
    /// Zones qui l'ont reçu de nous.
    told: HashSet<String>,
}

impl WeatherLink {
    fn rank(&self) -> (u64, Reverse<usize>) {
        (self.revision, Reverse(self.origin))
    }

    fn message(&self, world: &mut World) -> Option<ZoneWeather> {
        let climate = climate_of(world);
        environment_of(world).map(|(environment, sky)| ZoneWeather {
            revision: self.revision,
            origin: self.origin,
            environment,
            sky,
            climate,
        })
    }

    /// Après la logique du tick de la zone `zone` : l'environnement à envoyer, et à qui.
    pub(crate) fn publish(
        &mut self,
        world: &mut World,
        zone: usize,
        peers: &HashSet<String>,
        step: f32,
    ) -> Option<(ZoneWeather, Vec<String>)> {
        let state = environment_of(world)?;
        let climate = climate_of(world);
        let (changed, ticks) = match &mut self.agreed {
            Some((watch, known)) => (
                watch.departs(&state, step) || other_climate(known.as_deref(), climate.as_deref()),
                watch.ticks(),
            ),
            None => {
                self.agreed = Some((EnvironmentWatch::new(state.clone()), climate.clone()));
                // Celui de la première zone vaut d'office ; les autres laissent aux zones déjà
                // en route le temps de donner le leur.
                (zone == 0, 0)
            }
        };
        let remind = ticks >= REMIND_TICKS;
        if changed || remind && self.revision == 0 {
            self.revision += 1;
            self.origin = zone;
        }
        let changed = changed || remind;
        if changed {
            self.told.clear();
            self.agreed = Some((EnvironmentWatch::new(state), climate));
        }
        self.told.retain(|name| peers.contains(name));
        if self.revision == 0 || self.origin != zone {
            return None;
        }
        let to: Vec<String> = peers.difference(&self.told).cloned().collect();
        if to.is_empty() {
            return None;
        }
        self.told.extend(to.iter().cloned());
        Some((self.message(world)?, to))
    }

    /// Environnement d'une autre zone. Renvoie le nôtre à lui rendre si le sien est périmé.
    pub(crate) fn receive(&mut self, world: &mut World, got: ZoneWeather) -> Option<ZoneWeather> {
        let theirs = (got.revision, Reverse(got.origin));
        if theirs < self.rank() {
            return self.message(world);
        }
        let state = (got.environment, got.sky);
        // Un simple rappel ne touche à rien si nous sommes à l'heure.
        let same = theirs == self.rank()
            && environment_of(world)
                .is_some_and(|ours| !EnvironmentWatch::new(state.clone()).departs(&ours, 0.0));
        (self.revision, self.origin) = (got.revision, got.origin);
        if !same {
            // Une zone sans environnement en reçoit un, avec un numéro : les outils le règlent.
            if environment_of(world).is_none()
                && let Some(mut ids) = world.get_resource_mut::<IdAllocator>()
            {
                let id = ids.allocate();
                world.spawn((id, Name("environnement".to_owned()), state.0));
            }
            write_environment(world, state.clone());
            let entity = world
                .query_filtered::<Entity, With<Environment>>()
                .iter(world)
                .next();
            if let Some(mut entity) = entity.and_then(|e| world.get_entity_mut(e).ok()) {
                match &got.climate {
                    Some(climate) => entity.insert((**climate).clone()),
                    None => entity.remove::<Climate>(),
                };
            }
            self.agreed = Some((EnvironmentWatch::new(state), got.climate));
        }
        None
    }
}
