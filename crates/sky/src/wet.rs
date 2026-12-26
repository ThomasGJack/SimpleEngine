//! Eau laissée au sol par la pluie : elle monte pendant l'averse, puis s'évapore. Elle se
//! recalcule en remontant le temps, si bien qu'un joueur qui arrive après l'averse voit le même
//! sol mouillé que les autres.

use glam::DVec2;
pub use se_ecs::evaporation;
use se_ecs::{DRIFT_ALTITUDES, Environment, LivingSky, WET_MEMORY, wind_aloft};

use crate::SkyNow;

/// Eau qu'un sol dur retient avant de ruisseler (mm).
pub const FILM: f32 = 0.5;
/// Pas de calcul (s).
const STEP: f32 = 90.0;

/// Film d'eau (mm) après `dt` secondes sous `rain` mm/h, avec `drying` mm/h d'évaporation.
#[must_use]
pub fn film_step(film: f32, rain: f32, drying: f32, dt: f32) -> f32 {
    let change = (rain - drying) * dt / 3600.0;
    // Réglages impossibles (température infinie) : l'eau reste comme elle est.
    if change.is_nan() {
        return film;
    }
    (film + change).clamp(0.0, FILM)
}

/// Le ciel tel qu'il était il y a `seconds`, au même vent.
#[must_use]
pub fn rewound(sky: &LivingSky, env: &Environment, seconds: f32) -> LivingSky {
    let mut then = sky.clone();
    then.clock -= f64::from(seconds);
    for (drift, altitude) in then.drift.iter_mut().zip(DRIFT_ALTITUDES) {
        let wind = wind_aloft(env.wind, altitude);
        drift[0] -= f64::from(wind[0] * seconds);
        drift[1] -= f64::from(wind[1] * seconds);
    }
    then
}

/// Un morceau du passé vu d'un ensemble de lieux.
#[derive(Debug, Clone, PartialEq)]
pub struct Spell {
    /// Durée (s).
    pub seconds: f32,
    /// Pluie en chaque lieu (mm/h) ; vide s'il n'est rien tombé.
    pub rain: Vec<f32>,
    /// Eau (mm/h) que l'air reprend à un sol mouillé où il ne pleut pas.
    pub drying: f32,
}

/// Pluie et séchage en chacun des lieux `places` (X, Z), tous à moins de `reach` mètres de
/// `around`, du plus ancien au plus récent, entre l'horloge `from` et maintenant.
#[must_use]
pub fn spells(
    sky: &LivingSky,
    env: &Environment,
    places: &[DVec2],
    (around, reach): (DVec2, f64),
    from: f64,
) -> Vec<Spell> {
    let span = (sky.clock - from).clamp(0.0, f64::from(WET_MEMORY));
    let steps = (span / f64::from(STEP)).ceil().max(1.0) as usize;
    let length = span / steps as f64;
    // Un ciel qui n'a pas encore vécu : ce qu'il montre dure depuis toujours.
    let still = sky.falls.is_empty();
    let present = SkyNow::new(sky, env);
    let dry_now = evaporation(sky, env, present.cover.stratus);
    let mut out = Vec::with_capacity(steps);
    for k in (0..steps).rev() {
        let then = rewound(sky, env, ((k as f64 + 0.5) * length) as f32);
        let now = SkyNow::new(&then, env);
        let (layer, drying) = if still {
            (present.layer_rain(), dry_now)
        } else {
            let half = 0.5 * length;
            let [a, b] = [-half, half].map(|d| sky.fall_at(then.clock + d).dried);
            (
                sky.fall_at(then.clock).rain,
                ((b - a) / length.max(1e-6) * 3600.0) as f32,
            )
        };
        let mut cells = now.cells(around, reach);
        cells.retain(|c| c.rain > 0.0);
        let rain = if cells.is_empty() && layer <= 0.0 {
            Vec::new()
        } else {
            (places.iter())
                .map(|at| layer + cells.iter().map(|c| c.rain_at(*at)).sum::<f32>())
                .collect()
        };
        out.push(Spell {
            seconds: length as f32,
            rain,
            drying,
        });
    }
    out
}

/// Film d'eau (mm) en chacun des lieux `places` (X, Z), tous à moins de `reach` mètres de
/// `around`.
#[must_use]
pub fn films(
    sky: &LivingSky,
    env: &Environment,
    places: &[DVec2],
    around: (DVec2, f64),
) -> Vec<f32> {
    let mut out = vec![0.0; places.len()];
    let start = sky.clock - f64::from(WET_MEMORY);
    for spell in spells(sky, env, places, around, start) {
        for (i, film) in out.iter_mut().enumerate() {
            let rain = spell.rain.get(i).copied().unwrap_or_default();
            // Sous l'averse, l'air est saturé : rien ne sèche.
            let drying = if rain > 0.1 { 0.0 } else { spell.drying };
            *film = film_step(*film, rain, drying, spell.seconds);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_ecs::{CloudCover, WeatherSystem, WeatherSystemKind};

    #[test]
    fn a_passing_storm_soaks_the_ground_then_it_dries() {
        let env = Environment {
            time_of_day: 14.0,
            wind: [3.0, 0.0],
            ..Environment::default()
        };
        let mut sky = LivingSky {
            cover: Some(CloudCover {
                cumulus: 0.1,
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
        let town = DVec2::ZERO;
        let film = |sky: &LivingSky| films(sky, &env, &[town], (town, 100.0))[0];
        assert_eq!(film(&sky), 0.0);
        // Suivi pas à pas, comme un joueur présent depuis le début.
        let mut lived = 0.0;
        let mut wettest: f32 = 0.0;
        for i in 0..180 {
            let now = SkyNow::new(&sky, &env);
            let rain = now.sample(0.0, 0.0).rain;
            let drying = if rain > 0.1 {
                0.0
            } else {
                evaporation(&sky, &env, 0.0)
            };
            lived = film_step(lived, rain, drying, 30.0);
            sky.advance(30.0, &env);
            if i % 20 == 0 {
                // Le même qu'un joueur qui arrive maintenant.
                let told = film(&sky);
                assert!((told - lived).abs() < 0.12, "{told} contre {lived} mm");
                wettest = wettest.max(told);
            }
        }
        assert!(wettest > 0.9 * FILM, "{wettest} mm");
        assert_eq!(film(&sky), 0.0);
        // Un bitume sèche en une demi-heure à une heure au soleil d'été.
        let minutes = FILM / evaporation(&sky, &env, 0.1) * 60.0;
        assert!((25.0..70.0).contains(&minutes), "{minutes} min");
    }
}
