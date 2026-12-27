//! Phase 159 : eau sur la route sous un ciel vivant. L'averse mouille un quartier et pas l'autre,
//! puis la route sèche ; l'adhérence des roues suit.

use std::collections::HashMap;

use glam::{DVec2, Vec3};
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_ecs::{Environment, LivingSky, Weather};
use se_sky::{FILM, SkyNow, evaporation, film_step, films};

use crate::real::state::AIR_TEMPERATURE;
use crate::solid::only;

/// Côté (m) des carrés de route suivis : la pluie varie peu en dessous.
const SQUARE: f32 = 64.0;
/// Temps du ciel (s) entre deux mises à jour d'un carré, et au-delà duquel tout est repris.
const REFRESH: f64 = 2.0;
const LOST: f64 = 90.0;
/// Temps du ciel (s) après lequel un carré où plus rien ne roule est oublié.
const FORGET: f64 = 600.0;

/// Eau (mm) des carrés de route où roule un véhicule.
#[derive(Resource, Debug, Default)]
struct RoadWater {
    squares: HashMap<(i32, i32), Square>,
    /// Tick où un carré a été calculé depuis toute son histoire : un seul par tick.
    started: Option<u64>,
}

#[derive(Debug, Clone, Copy)]
struct Square {
    film: f32,
    clock: f64,
}

/// Eau et neige sur la route (0 à 1 chacune) en `at`. `before` : l'eau déjà connue du véhicule,
/// gardée quand celle du lieu attend son tour d'être calculée.
#[must_use]
pub fn road_weather(world: &mut World, at: Vec3, before: f32) -> (f32, f32) {
    let Some(env) = only::<Environment>(world).copied() else {
        return (0.0, 0.0);
    };
    let snow = env.snow.clamp(0.0, 1.0);
    if only::<LivingSky>(world).is_none() {
        let wet = match env.weather {
            Weather::Rain => 0.6,
            Weather::Storm => 1.0,
            _ => 0.0,
        };
        return (wet, snow);
    }
    let tick = world.get_resource::<se_core::Tick>().map_or(0, |t| t.0);
    world.init_resource::<RoadWater>();
    let film = world.resource_scope::<RoadWater, _>(|world, mut water| {
        only::<LivingSky>(world).and_then(|sky| water.film(sky, &env, at, tick))
    });
    (film.map_or(before, |mm| (mm / FILM).clamp(0.0, 1.0)), snow)
}

/// Température de l'air (°C) selon la météo de la scène, au demi-degré : elle voyage avec l'état de
/// la voiture. Sans météo, celle des essais.
#[must_use]
pub(crate) fn air_temperature(world: &mut World) -> f32 {
    only::<Environment>(world).map_or(AIR_TEMPERATURE, |env| {
        (2.0 * (env.air_temperature() - 273.15)).round() * 0.5
    })
}

impl RoadWater {
    fn film(&mut self, sky: &LivingSky, env: &Environment, at: Vec3, tick: u64) -> Option<f32> {
        let key = [at.x, at.z].map(|v| (v / SQUARE).floor() as i32);
        let key = (key[0], key[1]);
        let center = (DVec2::new(key.0.into(), key.1.into()) + 0.5) * f64::from(SQUARE);
        let known = self.squares.get(&key).copied();
        if let Some(square) = known
            && (0.0..REFRESH).contains(&(sky.clock - square.clock))
        {
            return Some(square.film);
        }
        let film = match known {
            Some(square) if (0.0..LOST).contains(&(sky.clock - square.clock)) => {
                let here = SkyNow::new(sky, env).sample(center.x, center.y);
                // La neige ne coule pas : elle compte à part.
                let rain = if here.snowing { 0.0 } else { here.rain };
                let drying = if rain > 0.1 {
                    0.0
                } else {
                    evaporation(sky, env, here.cover)
                };
                let passed = (sky.clock - square.clock) as f32;
                film_step(square.film, rain, drying, passed)
            }
            _ if self.started == Some(tick) => return known.map(|s| s.film),
            _ => {
                self.started = Some(tick);
                self.squares
                    .retain(|_, s| (0.0..FORGET).contains(&(sky.clock - s.clock)));
                if SkyNow::new(sky, env).sky.temperature < 1.0 {
                    0.0
                } else {
                    films(sky, env, &[center], (center, 100.0))[0]
                }
            }
        };
        self.squares.insert(
            key,
            Square {
                film,
                clock: sky.clock,
            },
        );
        Some(film)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use se_ecs::{CloudCover, WeatherSystem, WeatherSystemKind};

    /// L'orage passe sur une route et pas sur l'autre ; un véhicule arrivé après la pluie trouve
    /// la même route mouillée que celui qui y roulait déjà.
    #[test]
    fn a_storm_wets_the_road_under_it_only() {
        let env = Environment {
            time_of_day: 14.0,
            ..Environment::default()
        };
        let mut sky = LivingSky {
            cover: Some(CloudCover {
                cumulus: 0.0,
                stratus: 0.0,
                cirrus: 0.0,
                rain: 0.0,
            }),
            ..LivingSky::default()
        };
        sky.add(WeatherSystem {
            velocity: Some([12.0, 0.0]),
            ..WeatherSystem::of_kind(WeatherSystemKind::Storm, [-12_000.0, 0.0])
        });
        let mut world = World::new();
        let entity = world.spawn((env, sky)).id();
        let (under, aside) = (Vec3::ZERO, Vec3::new(0.0, 0.0, 9000.0));
        let mut wettest = 0.0f32;
        for i in 0..5400 {
            world.insert_resource(se_core::Tick(2 * i));
            let (wet, _) = road_weather(&mut world, under, 0.0);
            wettest = wettest.max(wet);
            world.insert_resource(se_core::Tick(2 * i + 1));
            assert_eq!(road_weather(&mut world, aside, 0.0).0, 0.0);
            if i % 600 == 599 {
                world.insert_resource(se_core::Tick(2 * i));
                let newcomer = world.remove_resource::<RoadWater>().unwrap();
                let (told, _) = road_weather(&mut world, under, 0.0);
                assert!((told - wet).abs() < 0.25, "{told} contre {wet}");
                world.insert_resource(newcomer);
            }
            world
                .get_mut::<LivingSky>(entity)
                .unwrap()
                .advance(1.0, &env);
        }
        assert!(wettest > 0.9, "{wettest}");
        assert_eq!(road_weather(&mut world, under, 0.0).0, 0.0, "séchée");
    }
}
