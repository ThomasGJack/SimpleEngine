//! Eau laissée au sol par la pluie : elle monte pendant l'averse, puis s'évapore. Elle se
//! recalcule en remontant le temps, si bien qu'un joueur qui arrive après l'averse voit le même
//! sol mouillé que les autres.

use glam::DVec2;
use se_ecs::{DRIFT_ALTITUDES, Environment, LivingSky, WET_MEMORY, wind_aloft};

use crate::SkyNow;
use crate::air::saturation_pressure;

/// Eau qu'un sol dur retient avant de ruisseler (mm).
pub const FILM: f32 = 0.5;
/// Pas de calcul (s).
const STEP: f32 = 90.0;

/// Évaporation d'un sol mouillé (mm/h) sous un ciel couvert à `cover` : formule de Penman
/// (1948), une part pour le soleil, une part pour le vent et l'air sec.
#[must_use]
pub fn evaporation(sky: &LivingSky, env: &Environment, cover: f32) -> f32 {
    let t = sky.temperature;
    let full = saturation_pressure(t);
    // Pente de la pression de vapeur (hPa/°C) et constante psychrométrique.
    let slope = full * 17.27 * 237.3 / (t + 237.3).powi(2);
    let share = slope / (slope + 0.66);
    let height = ((env.time_of_day - 6.0) / 12.0 * std::f32::consts::PI)
        .sin()
        .max(0.0);
    let sun = 700.0 * height * (1.0 - 0.75 * cover.clamp(0.0, 1.0));
    // 2,45 MJ évaporent 1 mm d'eau par mètre carré.
    let by_sun = sun * 3600.0 / 2.45e6;
    let wind = glam::Vec2::from(env.wind).length();
    let by_air = 0.26 * (1.0 + 0.54 * wind) * full * (1.0 - sky.humidity) / 24.0;
    share * by_sun + (1.0 - share) * by_air
}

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

/// Film d'eau (mm) en chacun des lieux `places` (X, Z), tous à moins de `reach` mètres de
/// `around`.
#[must_use]
pub fn films(
    sky: &LivingSky,
    env: &Environment,
    places: &[DVec2],
    (around, reach): (DVec2, f64),
) -> Vec<f32> {
    let mut out = vec![0.0; places.len()];
    let steps = (WET_MEMORY / STEP) as usize;
    for k in (0..steps).rev() {
        let then = rewound(sky, env, (k as f32 + 0.5) * STEP);
        let now = SkyNow::new(&then, env);
        let mut cells = now.cells(around, reach);
        cells.retain(|c| c.rain > 0.0);
        if cells.is_empty() && now.layer_rain() <= 0.0 && out.iter().all(|w| *w <= 0.0) {
            continue;
        }
        let dry = evaporation(sky, env, now.cover.stratus);
        for (film, at) in out.iter_mut().zip(places) {
            let rain = now.layer_rain() + cells.iter().map(|c| c.rain_at(*at)).sum::<f32>();
            // Sous l'averse, l'air est saturé : rien ne sèche.
            let drying = if rain > 0.1 { 0.0 } else { dry };
            *film = film_step(*film, rain, drying, STEP);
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
