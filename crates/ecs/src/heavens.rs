//! Ciel réglé à la main (phase 211) : lumière des villes, étoiles, soleil et lunes d'un monde
//! inventé. Il voyage avec l'[`crate::Environment`] : tous les joueurs voient le même.

use serde::{Deserialize, Serialize};

/// Réglages du ciel. Absents, ils valent ceux de la Terre, à la campagne.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Heavens {
    /// Lumière des villes dans le ciel de nuit (0 : campagne noire, 1 : centre d'une métropole).
    pub town: f32,
    /// Éclat des étoiles (1 : celui de la Terre).
    pub stars: f32,
    /// Diamètre apparent du soleil (degrés).
    pub sun_size: f32,
    /// Couleur (RGB linéaire) du soleil au-dessus de l'air.
    pub sun_color: [f32; 3],
    /// Force du soleil (1 : le nôtre).
    pub sun_power: f32,
    /// Lunes inventées. S'il y en a, elles remplacent la nôtre.
    pub moons: [Option<Moon>; 2],
}

impl Default for Heavens {
    fn default() -> Self {
        Self {
            town: 0.0,
            stars: 1.0,
            sun_size: 0.533,
            sun_color: [1.0; 3],
            sun_power: 1.0,
            moons: [None; 2],
        }
    }
}

/// Lune inventée. Elle suit les lois de la nôtre : elle retarde un peu chaque jour, et sa phase
/// découle de sa place par rapport au soleil.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Moon {
    /// Diamètre apparent (degrés ; la nôtre : 0,52).
    pub size: f32,
    /// Couleur (RGB linéaire) de son sol.
    pub color: [f32; 3],
    /// Jours d'une pleine lune à la suivante.
    pub period: f32,
    /// Âge au jour 0, en part de la période (0 : nouvelle, 0,5 : pleine).
    pub phase: f32,
    /// Écart le plus grand avec le chemin du soleil (degrés).
    pub tilt: f32,
}

impl Default for Moon {
    fn default() -> Self {
        Self {
            size: 0.52,
            color: [1.0; 3],
            period: 29.53,
            phase: 0.5,
            tilt: 5.0,
        }
    }
}

impl Moon {
    /// Âge (0 à 1) au jour `day`.
    #[must_use]
    pub fn age(&self, day: f64) -> f64 {
        (day / f64::from(self.period.max(0.1)) + f64::from(self.phase)).rem_euclid(1.0)
    }
}

impl Heavens {
    /// Vérifie que les réglages ont un sens.
    ///
    /// # Errors
    /// Valeur hors limites ; l'erreur dit laquelle et ce qui est attendu.
    pub fn validate(&self) -> Result<(), String> {
        let within = |name: &str, v: f32, low: f32, high: f32| {
            if (low..=high).contains(&v) {
                Ok(())
            } else {
                Err(format!("{name} {v} : de {low} à {high} attendu"))
            }
        };
        within("town", self.town, 0.0, 1.0)?;
        within("stars", self.stars, 0.0, 10.0)?;
        within("sun_size", self.sun_size, 0.05, 20.0)?;
        within("sun_power", self.sun_power, 0.0, 10.0)?;
        for v in self.sun_color {
            within("sun_color", v, 0.0, 1.0)?;
        }
        for moon in self.moons.iter().flatten() {
            within("moons.size", moon.size, 0.05, 40.0)?;
            within("moons.period", moon.period, 0.1, 10_000.0)?;
            within("moons.phase", moon.phase, 0.0, 1.0)?;
            within("moons.tilt", moon.tilt, 0.0, 90.0)?;
            for v in moon.color {
                within("moons.color", v, 0.0, 1.0)?;
            }
        }
        Ok(())
    }
}
