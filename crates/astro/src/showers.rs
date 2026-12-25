//! Étoiles filantes : essaims annuels et fond de toutes les nuits.

use glam::DVec3;

use crate::stars::direction;

/// Essaim annuel. Valeurs du calendrier de l'International Meteor Organization.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shower {
    /// Nom français.
    pub name: &'static str,
    /// Longitude du soleil au maximum (degrés, écliptique de 2000).
    pub peak: f64,
    /// Étoiles filantes par heure au maximum, radiant au zénith et ciel noir.
    pub rate: f64,
    /// Décroissance de part et d'autre du maximum (puissance de 10 par degré).
    pub fade: f64,
    /// Point du ciel d'où elles semblent venir : ascension droite et déclinaison (degrés, 2000).
    pub radiant: [f64; 2],
    /// Vitesse d'entrée (km/s).
    pub speed: f64,
}

const fn shower(
    name: &'static str,
    [peak, rate, fade]: [f64; 3],
    radiant: [f64; 2],
    speed: f64,
) -> Shower {
    Shower {
        name,
        peak,
        rate,
        fade,
        radiant,
        speed,
    }
}

/// Essaims visibles à l'œil nu.
pub const SHOWERS: [Shower; 9] = [
    shower("Quadrantides", [283.15, 110.0, 2.5], [230.0, 49.0], 41.0),
    shower("Lyrides", [32.32, 18.0, 0.22], [271.0, 34.0], 49.0),
    shower("Êta aquarides", [45.5, 50.0, 0.08], [338.0, -1.0], 66.0),
    shower("Delta aquarides", [127.0, 25.0, 0.09], [340.0, -16.0], 41.0),
    shower("Perséides", [140.0, 100.0, 0.2], [48.0, 58.0], 59.0),
    shower("Orionides", [208.0, 20.0, 0.12], [95.0, 16.0], 66.0),
    shower("Léonides", [235.27, 10.0, 0.39], [152.0, 22.0], 71.0),
    shower("Géminides", [262.2, 150.0, 0.39], [112.0, 33.0], 35.0),
    shower("Ursides", [270.7, 10.0, 0.61], [217.0, 76.0], 33.0),
];

/// Étoiles filantes isolées, toute l'année (par heure, ciel noir).
pub const SPORADIC: f64 = 8.0;

impl Shower {
    /// Taux horaire quand le soleil est à cette longitude (degrés), radiant au zénith.
    #[must_use]
    pub fn rate_at(&self, sun_longitude: f64) -> f64 {
        let off = (sun_longitude - self.peak + 180.0).rem_euclid(360.0) - 180.0;
        self.rate * 10f64.powf(-self.fade * off.abs())
    }

    /// Direction du radiant (équateur de 2000).
    #[must_use]
    pub fn direction(&self) -> DVec3 {
        direction(self.radiant[0], self.radiant[1])
    }
}

/// Essaims qui donnent au moins une étoile filante par heure ce jour-là.
pub fn active(sun_longitude: f64) -> impl Iterator<Item = (&'static Shower, f64)> {
    (SHOWERS.iter())
        .map(move |s| (s, s.rate_at(sun_longitude)))
        .filter(|(_, rate)| *rate >= 1.0)
}
