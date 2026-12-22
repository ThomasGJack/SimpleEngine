//! Le temps de chaque jour.
//!
//! Le soleil et l'évaporation viennent des équations de la FAO (Allen et al., « Crop
//! evapotranspiration », FAO-56, 1998) ; la suite de jours secs et pluvieux suit la méthode des
//! générateurs de temps (Richardson, 1981), sans mémoire : chaque jour se calcule seul.

use std::f32::consts::{PI, TAU};

use se_ecs::{Climate, YearClock};

use crate::unit;

/// Refroidissement avec la hauteur (°C/m).
pub const LAPSE: f32 = 0.0065;

/// Temps d'un jour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DayWeather {
    /// Jour depuis l'an 0.
    pub day: i64,
    /// Jour de l'année vu du nord (0 à 365).
    pub season_day: f32,
    /// Température moyenne (°C).
    pub mean: f32,
    /// La plus basse (°C).
    pub low: f32,
    /// La plus haute (°C).
    pub high: f32,
    /// Pluie ou eau de la neige (mm).
    pub rain: f32,
    /// Lumière du soleil reçue au sol (MJ/m²).
    pub light: f32,
    /// Durée du jour (h).
    pub daylight: f32,
    /// Évaporation d'une pelouse bien arrosée (mm).
    pub evaporation: f32,
}

/// Lumière du soleil en haut de l'atmosphère (MJ/m² par jour) et durée du jour (h) : FAO-56,
/// équations 21 à 34.
#[must_use]
pub fn sunlight(clock: &YearClock) -> (f32, f32) {
    let day = clock.day_of_year().floor() + 1.0;
    let (lat, dec) = (clock.latitude.to_radians(), clock.declination());
    let distance = 1.0 + 0.033 * (TAU * day / 365.0).cos();
    let sunset = (-lat.tan() * dec.tan()).clamp(-1.0, 1.0).acos();
    let top = 24.0 * 60.0 / PI
        * 0.0820
        * distance
        * (sunset * lat.sin() * dec.sin() + lat.cos() * dec.cos() * sunset.sin());
    (top.max(0.0), 24.0 / PI * sunset)
}

/// Évaporation de référence (mm/jour) : Hargreaves, FAO-56, équation 52.
#[must_use]
pub fn reference_evaporation(mean: f32, low: f32, high: f32, top: f32) -> f32 {
    (0.0023 * (mean + 17.8) * (high - low).max(0.0).sqrt() * 0.408 * top).max(0.0)
}

/// Tirage gaussien.
fn normal(seed: u64, a: i64, b: u64) -> f32 {
    let u = unit(seed, a as u64, b).max(1e-6);
    let v = unit(seed, a as u64, b ^ 0x55aa);
    (-2.0 * u.ln()).sqrt() * (TAU * v).cos()
}

/// Tirage gaussien qui se prolonge d'un jour sur l'autre.
fn lasting(seed: u64, day: i64, channel: u64, weights: &[f32]) -> f32 {
    let mut sum = 0.0;
    let mut norm = 0.0;
    for (i, w) in weights.iter().enumerate() {
        sum += w * normal(seed, day - i as i64, channel);
        norm += w * w;
    }
    sum / norm.sqrt()
}

/// Part des tirages gaussiens plus petits que `z` (approximation logistique, à 0,01 près).
fn share_below(z: f32) -> f32 {
    1.0 / (1.0 + (-1.702 * z).exp())
}

/// Temps du jour `day` à la hauteur `altitude` (m, axe Y).
#[must_use]
pub fn weather_of(climate: &Climate, latitude: f32, day: i64, altitude: f32) -> DayWeather {
    let clock = YearClock {
        day: day as f64,
        latitude,
        ..YearClock::default()
    };
    let season_day = clock.northern_day();
    // Le plus chaud arrive un mois après le solstice.
    let wave = (TAU * (season_day - 201.0) / 365.0).cos();
    let spell = lasting(climate.seed, day, 1, &[1.0, 0.8, 0.6, 0.4, 0.2]);
    let mean = climate.temperature + climate.yearly_swing * wave + 2.6 * spell
        - LAPSE * (altitude - climate.altitude);

    let bias = 1.0 + climate.summer_rain.clamp(-1.0, 1.0) * wave;
    let chance = (climate.rainy_days.clamp(0.0, 1.0) * (0.5 + 0.5 * bias)).min(0.98);
    let wet = share_below(lasting(climate.seed, day, 2, &[1.0, 0.55])) < chance;
    let rain = if wet && climate.rain > 0.0 {
        // Beaucoup de petites pluies, quelques grosses (loi exponentielle), et le total de
        // l'année attendu.
        let average = climate.rain * bias / (365.0 * chance);
        -average * unit(climate.seed, day as u64, 3).max(1e-4).ln()
    } else {
        0.0
    };
    let swing = climate.daily_swing.max(0.0) * if wet { 0.6 } else { 1.12 };
    let (low, high) = (mean - swing / 2.0, mean + swing / 2.0);
    let (top, daylight) = sunlight(&clock);
    DayWeather {
        day,
        season_day,
        mean,
        low,
        high,
        rain,
        light: (0.16 * swing.sqrt()).min(0.75) * top,
        daylight,
        evaporation: reference_evaporation(mean, low, high, top),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock(day: f64, latitude: f32) -> YearClock {
        YearClock {
            day,
            latitude,
            ..YearClock::default()
        }
    }

    #[test]
    fn the_sun_matches_the_fao_examples() {
        // FAO-56, exemples 8 et 9 : 3 septembre, 20° sud : 32,2 MJ/m² et 11,7 h.
        let (top, hours) = sunlight(&clock(245.0, -20.0));
        assert!((top - 32.2).abs() < 0.2, "{top}");
        assert!((hours - 11.7).abs() < 0.1, "{hours}");
        // Exemple 20 : Lyon en juillet, 5,0 mm par jour.
        let (top, _) = sunlight(&clock(195.0, 45.72));
        let et = reference_evaporation(20.7, 14.8, 26.6, top);
        assert!((et - 5.0).abs() < 0.15, "{et}");
    }

    #[test]
    fn each_climate_gets_its_rain_and_its_warmth() {
        for name in Climate::PRESETS {
            let (climate, latitude) = Climate::preset(name).unwrap();
            let days: Vec<DayWeather> = (0..365 * 30)
                .map(|d| weather_of(&climate, latitude, d, 0.0))
                .collect();
            let n = days.len() as f32;
            let rain = days.iter().map(|d| d.rain).sum::<f32>() / 30.0;
            let mean = days.iter().map(|d| d.mean).sum::<f32>() / n;
            let wet = days.iter().filter(|d| d.rain > 0.0).count() as f32 / n;
            assert!(
                (rain / climate.rain - 1.0).abs() < 0.1,
                "{name} : {rain} mm"
            );
            assert!(
                (mean - climate.temperature).abs() < 0.3,
                "{name} : {mean} °C"
            );
            assert!((wet - climate.rainy_days).abs() < 0.04, "{name} : {wet}");
        }
    }

    #[test]
    fn altitude_is_colder_and_the_south_is_reversed() {
        let climate = Climate::default();
        let low = weather_of(&climate, 46.0, 10, 0.0);
        let high = weather_of(&climate, 46.0, 10, 1000.0);
        assert!((low.mean - high.mean - 6.5).abs() < 1e-3);
        let january: f32 = (0..30)
            .map(|d| weather_of(&climate, -35.0, d, 0.0).mean)
            .sum();
        let july: f32 = (180..210)
            .map(|d| weather_of(&climate, -35.0, d, 0.0).mean)
            .sum();
        assert!(january > july + 30.0 * 10.0);
    }
}
