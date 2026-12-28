//! Ciel vivant (phase 159) : l'état des nuages et de la météo locale, porté par l'entité de
//! l'[`Environment`]. Les nuages eux-mêmes ne sont pas stockés : ils se déduisent de cet état
//! (crate `se_sky`), si bien que le serveur et tous les clients voient les mêmes.

use crate::component::Component;
use serde::{Deserialize, Serialize};

use crate::{Environment, Weather};

/// Durée (s) que met le ciel à passer d'une météo demandée à une autre.
const SETTLE: f32 = 90.0;
/// Durée (s) pendant laquelle un phénomène fini reste connu : le sol qu'il a mouillé sèche. Une
/// flaque de quelques millimètres met des heures à partir.
pub const WET_MEMORY: f32 = 21_600.0;
/// Plus long écart (s) entre deux points du passé gardés dans [`LivingSky::falls`].
const FALL_STEP: f64 = 600.0;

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
            Weather::Cloudless => (0.0, 0.0, 0.0, 0.0),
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

    /// Pluie (mm/h) qui tombe vraiment de la couche basse : encore mince, elle ne pleut pas.
    #[must_use]
    pub fn layer_rain(&self) -> f32 {
        let t = ((self.stratus - 0.4) / 0.4).clamp(0.0, 1.0);
        self.rain * t * t * (3.0 - 2.0 * t)
    }

    fn step(&mut self, goal: Self, part: f32) {
        let mix = |a: &mut f32, b: f32| *a += (b - *a) * part;
        mix(&mut self.cumulus, goal.cumulus);
        mix(&mut self.stratus, goal.stratus);
        mix(&mut self.cirrus, goal.cirrus);
        mix(&mut self.rain, goal.rain);
    }
}

/// Un point du passé de la couche de nuages, partout la même. Sans lui, un joueur qui arrive après
/// la pluie ne saurait pas que le sol est mouillé.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fall {
    /// Horloge du ciel (s).
    pub at: f64,
    /// Pluie de la couche basse à cet instant (mm/h).
    pub rain: f32,
    /// Eau (mm) qu'un sol toujours mouillé aurait rendue à l'air depuis le début du ciel.
    pub dried: f64,
}

/// Pression de vapeur saturante (hPa) à `celsius` (Bolton, 1980).
#[must_use]
pub fn saturation_pressure(celsius: f32) -> f32 {
    6.112 * (17.67 * celsius / (celsius + 243.5)).exp()
}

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
    let wind = env.wind[0].hypot(env.wind[1]);
    let by_air = 0.26 * (1.0 + 0.54 * wind) * full * (1.0 - sky.humidity) / 24.0;
    share * by_sun + (1.0 - share) * by_air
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
    /// Pluie et séchage des dernières heures, du plus ancien au plus récent ; s'écrit seul.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub falls: Vec<Fall>,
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
            falls: Vec::new(),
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
        self.remember(env);
        let clock = self.clock;
        self.systems
            .retain(|s| s.life <= 0.0 || clock - s.born < f64::from(s.life + WET_MEMORY));
    }

    /// Note la pluie de la couche basse et le séchage du dernier pas. Le dernier point avance avec
    /// l'horloge ; il se fige quand la pluie change ou au bout de dix minutes.
    fn remember(&mut self, env: &Environment) {
        let clock = self.clock;
        let cover = self.now(env);
        let rain = cover.layer_rain();
        let Some(last) = self.falls.last().copied() else {
            let first = Fall {
                at: clock,
                rain,
                dried: 0.0,
            };
            // Deux points : le début, et celui qui avance.
            self.falls = vec![first, first];
            return;
        };
        let passed = clock - last.at;
        // Un joueur qui se recale recule d'un rien : le passé est déjà écrit.
        if passed <= 0.0 {
            return;
        }
        let rate = f64::from(evaporation(self, env, cover.stratus)) / 3600.0;
        let dried = last.dried + if rate.is_finite() { rate * passed } else { 0.0 };
        let now = Fall {
            at: clock,
            rain,
            dried,
        };
        let fixed = self
            .falls
            .len()
            .checked_sub(2)
            .and_then(|i| self.falls.get(i));
        let moved = fixed.is_none_or(|f| {
            clock - f.at > FALL_STEP || (rain - f.rain).abs() > 0.2 + 0.05 * f.rain
        });
        if moved {
            self.falls.push(now);
        } else if let Some(end) = self.falls.last_mut() {
            *end = now;
        }
        let old = clock - f64::from(WET_MEMORY) - FALL_STEP;
        let gone = self.falls.iter().take_while(|f| f.at < old).count();
        // Celui qui précède sert encore à lire entre deux points.
        self.falls.drain(..gone.saturating_sub(1));
    }

    /// Pluie de la couche basse (mm/h) et séchage cumulé (mm) à l'horloge `at`. Avant les points
    /// connus, le premier tient : un ciel qui commence sous la pluie a déjà mouillé le sol.
    #[must_use]
    pub fn fall_at(&self, at: f64) -> Fall {
        let next = self.falls.partition_point(|f| f.at <= at);
        let (before, after) = (
            next.checked_sub(1).and_then(|i| self.falls.get(i)),
            self.falls.get(next),
        );
        match (before, after) {
            (Some(a), Some(b)) => {
                let part = ((at - a.at) / (b.at - a.at).max(1e-9)).clamp(0.0, 1.0);
                Fall {
                    at,
                    rain: a.rain + (b.rain - a.rain) * part as f32,
                    dried: a.dried + (b.dried - a.dried) * part,
                }
            }
            (Some(a), None) => Fall { at, ..*a },
            (None, Some(b)) => Fall { at, ..*b },
            (None, None) => Fall {
                at,
                ..Fall::default()
            },
        }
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
        if !(self.falls.iter())
            .all(|f| f.at.is_finite() && f.rain.is_finite() && f.dried.is_finite())
        {
            return Err("falls : valeur non finie".to_owned());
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

    #[test]
    fn past_rain_stays_known_after_it_stops() {
        let mut env = Environment {
            weather: Weather::Rain,
            ..Environment::default()
        };
        let mut sky = LivingSky::default();
        let mut fallen = 0.0;
        for i in 0..7200 {
            if i == 1800 {
                env.weather = Weather::Clear;
            }
            sky.advance(1.0, &env);
            fallen += f64::from(sky.now(&env).layer_rain()) / 3600.0;
        }
        assert_eq!(sky.now(&env).layer_rain(), 0.0);
        let read: f64 = (0..7200)
            .map(|i| f64::from(sky.fall_at(f64::from(i) + 0.5).rain) / 3600.0)
            .sum();
        assert!(
            (read / fallen - 1.0).abs() < 0.02,
            "{read} contre {fallen} mm"
        );
        assert!(sky.falls.len() < 40, "{} points", sky.falls.len());
        let dried = sky.fall_at(7200.0).dried;
        assert!((0.3..2.0).contains(&dried), "{dried} mm");
        // Rechargé depuis un fichier, le même ciel.
        let text = serde_json::to_string(&sky).unwrap();
        assert_eq!(serde_json::from_str::<LivingSky>(&text).unwrap(), sky);
    }
}
