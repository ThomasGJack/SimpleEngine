//! Ciel vivant (phase 159) : l'état des nuages et de la météo locale, porté par l'entité de
//! l'[`Environment`]. Les nuages eux-mêmes ne sont pas stockés : ils se déduisent de cet état
//! (crate `se_sky`), si bien que le serveur et tous les clients voient les mêmes.

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

use crate::{Environment, Weather};

/// Durée (s) que met le ciel à passer d'une météo demandée à une autre.
const SETTLE: f32 = 90.0;
/// Durée (s) pendant laquelle un phénomène fini reste connu : le sol qu'il a mouillé sèche.
pub const WET_MEMORY: f32 = 9000.0;

/// Phénomène local qui traverse la carte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeatherSystemKind {
    /// Averse : un gros cumulus et sa pluie.
    #[default]
    Shower,
    /// Orage : cumulonimbus à enclume, forte pluie, éclairs.
    Storm,
    /// Front : une ligne d'orages perpendiculaire à sa marche.
    Front,
}

impl WeatherSystemKind {
    /// Tous les phénomènes.
    pub const ALL: [Self; 3] = [Self::Shower, Self::Storm, Self::Front];

    /// Nom dans les fichiers et les outils.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Shower => "shower",
            Self::Storm => "storm",
            Self::Front => "front",
        }
    }
}

/// Une averse, un orage ou un front.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeatherSystem {
    /// Numéro, unique dans le ciel.
    #[serde(default)]
    pub id: u32,
    /// Phénomène.
    #[serde(default)]
    pub kind: WeatherSystemKind,
    /// Centre (X, Z) à sa naissance (m).
    pub position: [f64; 2],
    /// Vitesse (X, Z) en m/s ; absente : le vent de son altitude le pousse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub velocity: Option<[f32; 2]>,
    /// Rayon de la pluie (m).
    #[serde(default = "WeatherSystem::default_radius")]
    pub radius: f32,
    /// Longueur d'un front (m).
    #[serde(default = "WeatherSystem::default_length")]
    pub length: f32,
    /// Pluie au cœur (mm/h).
    #[serde(default = "WeatherSystem::default_rain")]
    pub rain: f32,
    /// Éclairs par minute.
    #[serde(default)]
    pub lightning: f32,
    /// Horloge du ciel à sa naissance (s).
    #[serde(default)]
    pub born: f64,
    /// Dérive du vent déjà parcourue à sa naissance (m).
    #[serde(default)]
    pub anchor: [f64; 2],
    /// Durée de vie (s) ; 0 : ne finit pas.
    #[serde(default = "WeatherSystem::default_life")]
    pub life: f32,
}

impl Default for WeatherSystem {
    fn default() -> Self {
        Self::of_kind(WeatherSystemKind::Shower, [0.0, 0.0])
    }
}

impl WeatherSystem {
    fn default_radius() -> f32 {
        1500.0
    }
    fn default_length() -> f32 {
        20_000.0
    }
    fn default_rain() -> f32 {
        15.0
    }
    fn default_life() -> f32 {
        3600.0
    }

    /// Phénomène aux grandeurs courantes, centré en `position`.
    #[must_use]
    pub fn of_kind(kind: WeatherSystemKind, position: [f64; 2]) -> Self {
        let (radius, rain, lightning, life) = match kind {
            WeatherSystemKind::Shower => (1500.0, 15.0, 0.0, 2400.0),
            WeatherSystemKind::Storm => (3000.0, 50.0, 4.0, 5400.0),
            WeatherSystemKind::Front => (2500.0, 40.0, 6.0, 7200.0),
        };
        Self {
            id: 0,
            kind,
            position,
            velocity: None,
            radius,
            length: Self::default_length(),
            rain,
            lightning,
            born: 0.0,
            anchor: [0.0; 2],
            life,
        }
    }
}

/// Parts du ciel couvertes par chaque sorte de nuages (0 à 1).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct CloudCover {
    /// Cumulus : nuages de beau temps, bourgeonnants, nés de l'air chaud qui monte.
    pub cumulus: f32,
    /// Stratus : couche grise et basse.
    pub stratus: f32,
    /// Cirrus : voile de glace à haute altitude.
    pub cirrus: f32,
    /// Pluie de la couche basse (mm/h), partout à la fois.
    pub rain: f32,
}

impl Default for CloudCover {
    fn default() -> Self {
        Self {
            cumulus: 0.25,
            stratus: 0.0,
            cirrus: 0.2,
            rain: 0.0,
        }
    }
}

impl CloudCover {
    /// Ciel qui correspond à une météo de l'[`Environment`].
    #[must_use]
    pub fn of(weather: Weather) -> Self {
        let (cumulus, stratus, cirrus, rain) = match weather {
            Weather::Clear => (0.12, 0.0, 0.15, 0.0),
            Weather::Cloudy => (0.45, 0.35, 0.3, 0.0),
            Weather::Rain => (0.1, 0.95, 0.3, 4.0),
            Weather::Storm => (0.5, 0.6, 0.5, 8.0),
            Weather::Fog => (0.0, 0.5, 0.1, 0.0),
            Weather::Snow => (0.0, 0.95, 0.2, 2.0),
        };
        Self {
            cumulus,
            stratus,
            cirrus,
            rain,
        }
    }

    fn step(&mut self, goal: Self, part: f32) {
        let mix = |a: &mut f32, b: f32| *a += (b - *a) * part;
        mix(&mut self.cumulus, goal.cumulus);
        mix(&mut self.stratus, goal.stratus);
        mix(&mut self.cirrus, goal.cirrus);
        mix(&mut self.rain, goal.rain);
    }
}

/// Ciel vivant d'une scène ou d'un serveur, sur l'entité de l'[`Environment`].
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LivingSky {
    /// Nuages voulus ; absents : ceux de la météo de l'[`Environment`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<CloudCover>,
    /// Température de l'air au sol (°C) : avec l'humidité, elle fixe la base des nuages.
    pub temperature: f32,
    /// Humidité de l'air au sol (0 à 1).
    pub humidity: f32,
    /// Instabilité (0 à 1) : hauteur que peuvent atteindre les nuages qui montent.
    pub instability: f32,
    /// Vitesse d'évolution : 1 réelle, 60 pour voir une heure de ciel en une minute.
    pub speed: f32,
    /// Graine des nuages.
    pub seed: u32,
    /// Averses, orages et fronts en cours.
    pub systems: Vec<WeatherSystem>,
    /// Horloge du ciel (s) ; avance seule.
    pub clock: f64,
    /// Nuages actuels : rejoignent peu à peu ceux qui sont voulus. Absents au départ.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<CloudCover>,
    /// Chemin parcouru par l'air (X, Z, en m) à basse, moyenne et haute altitude.
    pub drift: [[f64; 2]; 3],
}

impl Default for LivingSky {
    fn default() -> Self {
        Self {
            cover: None,
            temperature: 20.0,
            humidity: 0.55,
            instability: 0.5,
            speed: 1.0,
            seed: 1,
            systems: Vec::new(),
            clock: 0.0,
            current: None,
            drift: [[0.0; 2]; 3],
        }
    }
}

/// Altitudes (m) des trois couches de [`LivingSky::drift`].
pub const DRIFT_ALTITUDES: [f32; 3] = [1500.0, 4000.0, 9500.0];

/// Vent (X, Z) à l'altitude `altitude` au-dessus d'un sol où il vaut `ground` à 10 m : loi en
/// puissance 1/7 jusqu'à 1 000 m, puis renforcement régulier jusqu'au courant d'altitude ; il
/// tourne de 25° vers la droite en montant (spirale d'Ekman, hémisphère nord).
#[must_use]
pub fn wind_aloft(ground: [f32; 2], altitude: f32) -> [f32; 2] {
    let h = altitude.max(10.0);
    let factor =
        (h.min(1000.0) / 10.0).powf(1.0 / 7.0) + 1.2 * ((h - 1000.0) / 9000.0).clamp(0.0, 1.0);
    // X vers l'est, Z vers le sud : tourner à droite, c'est tourner de +X vers +Z.
    let (sin, cos) = (25f32.to_radians() * (h / 1000.0).min(1.0)).sin_cos();
    [
        (ground[0] * cos - ground[1] * sin) * factor,
        (ground[0] * sin + ground[1] * cos) * factor,
    ]
}

impl LivingSky {
    /// Nuages voulus sous la météo de `env`.
    #[must_use]
    pub fn goal(&self, env: &Environment) -> CloudCover {
        self.cover.unwrap_or_else(|| CloudCover::of(env.weather))
    }

    /// Nuages présents.
    #[must_use]
    pub fn now(&self, env: &Environment) -> CloudCover {
        self.current.unwrap_or_else(|| self.goal(env))
    }

    /// Avance de `dt` secondes de jeu sous `env`. Déterministe. Un `dt` négatif de quelques
    /// dixièmes de seconde recule l'horloge (affichage en retard sur le serveur).
    pub fn advance(&mut self, dt: f32, env: &Environment) {
        let goal = self.goal(env);
        let dt = dt * self.speed.clamp(0.0, 1000.0);
        let part = (1.0 - (-dt / SETTLE).exp()).max(0.0);
        self.current.get_or_insert(goal).step(goal, part);
        self.clock += f64::from(dt);
        for (drift, altitude) in self.drift.iter_mut().zip(DRIFT_ALTITUDES) {
            let wind = wind_aloft(env.wind, altitude);
            drift[0] += f64::from(wind[0] * dt);
            drift[1] += f64::from(wind[1] * dt);
        }
        let clock = self.clock;
        self.systems
            .retain(|s| s.life <= 0.0 || clock - s.born < f64::from(s.life + WET_MEMORY));
    }

    /// Horloge à part, ce ciel est-il un autre que `expected`, calculé ailleurs depuis le même
    /// départ ? Sert au serveur à savoir quand renvoyer le ciel.
    #[must_use]
    pub fn departs_from(&self, expected: &Self) -> bool {
        (self.clock - expected.clock).abs() > 0.25 * f64::from(self.speed.max(1.0))
            || self.cover != expected.cover
            || self.systems != expected.systems
            || self.seed != expected.seed
            || self.speed != expected.speed
            || self.temperature != expected.temperature
            || self.humidity != expected.humidity
            || self.instability != expected.instability
    }

    /// Fait naître un phénomène maintenant et renvoie son numéro.
    pub fn add(&mut self, mut system: WeatherSystem) -> u32 {
        system.id = 1 + self.systems.iter().map(|s| s.id).max().unwrap_or(0);
        system.born = self.clock;
        system.anchor = self.drift[1];
        self.systems.push(system);
        system.id
    }

    /// Centre actuel (X, Z) d'un phénomène.
    #[must_use]
    pub fn position_of(&self, system: &WeatherSystem) -> [f64; 2] {
        let moved = match system.velocity {
            Some(v) => {
                let age = self.clock - system.born;
                [f64::from(v[0]) * age, f64::from(v[1]) * age]
            }
            None => [
                self.drift[1][0] - system.anchor[0],
                self.drift[1][1] - system.anchor[1],
            ],
        };
        [system.position[0] + moved[0], system.position[1] + moved[1]]
    }

    /// Vérifie les réglages.
    ///
    /// # Errors
    /// Champ hors de ses limites, avec les limites.
    pub fn validate(&self) -> Result<(), String> {
        let within = |name: &str, v: f32, low: f32, high: f32| {
            if (low..=high).contains(&v) {
                Ok(())
            } else {
                Err(format!("{name} = {v} : attendu entre {low} et {high}"))
            }
        };
        within("temperature", self.temperature, -40.0, 50.0)?;
        within("humidity", self.humidity, 0.05, 1.0)?;
        within("instability", self.instability, 0.0, 1.0)?;
        within("speed", self.speed, 0.0, 1000.0)?;
        if let Some(c) = &self.cover {
            within("cover.cumulus", c.cumulus, 0.0, 1.0)?;
            within("cover.stratus", c.stratus, 0.0, 1.0)?;
            within("cover.cirrus", c.cirrus, 0.0, 1.0)?;
            within("cover.rain", c.rain, 0.0, 200.0)?;
        }
        for s in &self.systems {
            within("systems.radius", s.radius, 200.0, 20_000.0)?;
            within("systems.length", s.length, 0.0, 200_000.0)?;
            within("systems.rain", s.rain, 0.0, 300.0)?;
            within("systems.lightning", s.lightning, 0.0, 120.0)?;
            within("systems.life", s.life, 0.0, 86_400.0)?;
            if !s.position.iter().all(|v| v.is_finite()) {
                return Err("systems.position : valeur non finie".to_owned());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_sky_settles_and_moves_with_the_wind() {
        let mut env = Environment {
            wind: [10.0, 0.0],
            ..Environment::default()
        };
        let mut sky = LivingSky::default();
        let id = sky.add(WeatherSystem::of_kind(
            WeatherSystemKind::Storm,
            [-9000.0, 0.0],
        ));
        sky.advance(0.05, &env);
        assert_eq!(sky.now(&env), CloudCover::of(Weather::Clear));
        env.weather = Weather::Rain;
        let mut last = sky.now(&env).stratus;
        for _ in 0..6000 {
            sky.advance(0.05, &env);
            let now = sky.now(&env).stratus;
            assert!((now - last).abs() < 0.001, "saut de {last} à {now}");
            last = now;
        }
        assert!(last > 0.9);
        let storm = sky.systems[0];
        assert_eq!(storm.id, id);
        assert!(sky.position_of(&storm)[0] > -9000.0 + 10.0 * 300.0);
        // Plus haut, plus fort et tourné vers la droite.
        let high = wind_aloft(env.wind, 9500.0);
        assert!(high[0].hypot(high[1]) > 25.0 && high[1] > 0.0);
        sky.clock += 1e6;
        sky.advance(0.05, &env);
        assert!(sky.systems.is_empty());
    }

    #[test]
    fn bad_settings_say_their_limits() {
        let sky = LivingSky {
            humidity: 3.0,
            ..LivingSky::default()
        };
        assert!(sky.validate().unwrap_err().contains("0.05 et 1"));
        let json = r#"{"cover":{"cumulus":0.4},"systems":[{"position":[1,2],"kind":"front"}]}"#;
        let sky: LivingSky = serde_json::from_str(json).unwrap();
        assert!(sky.validate().is_ok());
    }
}
