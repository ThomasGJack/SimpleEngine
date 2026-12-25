//! Ciel vivant (phase 159) : nuages, averses, orages, éclairs et tonnerre.
//!
//! Tout se déduit de l'état [`se_ecs::LivingSky`] par des fonctions pures : le serveur n'envoie
//! que cet état, et chaque client recalcule les mêmes nuages, la même pluie et les mêmes
//! éclairs. La hauteur des nuages et l'eau qu'ils portent viennent de la physique de l'air
//! humide ([`Air`]). Les gouttes, le sol mouillé et les flaques suivent des mesures (phase 194) :
//! [`DropField`], [`Soil`].

mod air;
mod clouds;
mod drops;
mod map;
mod plan;
mod soil;
mod storm;
mod thunder;
mod wet;

use glam::{DVec2, Vec2};
use se_ecs::{CloudCover, Environment, LivingSky};

pub use air::{Air, TROPOPAUSE, Updraft, saturation_pressure, speed_of_sound, window_mist};
pub use clouds::{Cell, Outflow, Updrafts, air_of, cells, outflows, presence, velocity_of};
pub use drops::{DropField, fall_speed, mean_diameter, rate_of};
pub use map::SkyMap;
pub use plan::{Plan, Wanted, summon};
pub use soil::{Basins, Budget, Ground, GroundKind, Puddle, Soil, relief, wall_rain, wet_color};
pub use storm::{LONGEST_FLASH, MEDIAN_KILOAMPS, Strike, Stroke, strikes};
pub use thunder::{HEARD_WITHIN, THUNDER_RATE, Thunder};
pub use wet::{FILM, Spell, evaporation, film_step, films, rewound, spells};

/// Temps qu'il fait en un lieu.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LocalWeather {
    /// Part du ciel couverte (0 à 1).
    pub cover: f32,
    /// Pluie, ou neige fondue en eau (mm/h).
    pub rain: f32,
    /// `true` : il fait assez froid pour que ce soit de la neige.
    pub snowing: bool,
    /// Rafale (X, Z) que l'averse souffle au sol en s'étalant (m/s), à ajouter au vent.
    pub gust: Vec2,
}

/// Un ciel à un instant donné, prêt à être interrogé.
#[derive(Debug, Clone)]
pub struct SkyNow<'a> {
    /// État du ciel.
    pub sky: &'a LivingSky,
    /// Couvertures actuelles.
    pub cover: CloudCover,
    /// Ascensions dans l'air du jour.
    pub updrafts: Updrafts,
}

impl<'a> SkyNow<'a> {
    /// Ciel `sky` sous l'environnement `env`.
    #[must_use]
    pub fn new(sky: &'a LivingSky, env: &Environment) -> Self {
        Self {
            sky,
            cover: sky.now(env),
            updrafts: Updrafts::new(&air_of(sky)),
        }
    }

    /// Nuages à moins de `reach` mètres de `around` (X, Z).
    #[must_use]
    pub fn cells(&self, around: DVec2, reach: f64) -> Vec<Cell> {
        cells(self.sky, &self.cover, &self.updrafts, around, reach)
    }

    /// Temps qu'il fait au point (`x`, `z`).
    #[must_use]
    pub fn sample(&self, x: f64, z: f64) -> LocalWeather {
        let at = DVec2::new(x, z);
        self.sample_among(&self.cells(at, 100.0), at)
    }

    /// Même chose parmi des nuages déjà connus, pour interroger beaucoup de lieux voisins.
    #[must_use]
    pub fn sample_among(&self, cells: &[Cell], at: DVec2) -> LocalWeather {
        let mut clear = (1.0 - self.cover.stratus) * (1.0 - 0.3 * self.cover.cirrus);
        let mut rain = self.layer_rain();
        let mut gust = Vec2::ZERO;
        for cell in cells {
            clear *= 1.0 - cell.cover_at(at);
            rain += cell.rain_at(at);
            if cell.rain > 0.0 {
                gust += Outflow::new(cell.center, cell.radius, cell.rain).at(at);
            }
        }
        LocalWeather {
            cover: (1.0 - clear).clamp(0.0, 1.0),
            rain,
            snowing: self.sky.temperature < 1.0,
            gust,
        }
    }

    /// Pluie de la couche basse (mm/h), partout la même.
    #[must_use]
    pub fn layer_rain(&self) -> f32 {
        self.cover.layer_rain()
    }

    /// Éclairs partis entre `from` et `to` (horloge du ciel).
    #[must_use]
    pub fn strikes(&self, from: f64, to: f64) -> Vec<Strike> {
        strikes(self.sky, &self.updrafts, from, to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_ecs::{WeatherSystem, WeatherSystemKind};

    #[test]
    fn a_storm_waters_one_town_before_the_other() {
        let env = Environment {
            wind: [6.0, 0.0],
            ..Environment::default()
        };
        let mut sky = LivingSky {
            cover: Some(CloudCover {
                cumulus: 0.2,
                stratus: 0.0,
                cirrus: 0.0,
                rain: 0.0,
            }),
            ..LivingSky::default()
        };
        sky.add(WeatherSystem {
            velocity: Some([15.0, 0.0]),
            ..WeatherSystem::of_kind(WeatherSystemKind::Storm, [-10_000.0, 0.0])
        });
        let (mut west, mut east) = (None, None);
        let mut gust = 0.0f32;
        for second in 0..3000i32 {
            sky.advance(1.0, &env);
            let now = SkyNow::new(&sky, &env);
            let (a, b) = (now.sample(0.0, 0.0), now.sample(8000.0, 0.0));
            gust = gust.max(a.gust.length());
            for (first, w) in [(&mut west, a), (&mut east, b)] {
                if w.rain > 1.0 && first.is_none() {
                    *first = Some(second);
                }
            }
        }
        let (west, east) = (west.unwrap_or(0), east.unwrap_or(0));
        // 8 km à 15 m/s : 533 s d'écart.
        assert!(
            west > 0 && (east - west - 533).abs() < 30,
            "{west} s puis {east} s"
        );
        assert!((8.0..25.0).contains(&gust), "{gust} m/s");
    }
}
