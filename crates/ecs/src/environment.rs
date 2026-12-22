//! Environnement (phase 22) : heure, météo, vent, saison, neige accumulée, plus l'eau et
//! l'herbe dense. L'[`Environment`] est décidé par le serveur et envoyé à tous les clients :
//! tout le monde voit la même météo à la même heure.

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// Météo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weather {
    /// Ciel dégagé.
    #[default]
    Clear,
    /// Nuageux.
    Cloudy,
    /// Pluie.
    Rain,
    /// Orage (pluie forte, ciel sombre, vent).
    Storm,
    /// Brouillard épais.
    Fog,
    /// Neige (s'accumule au sol et sur la végétation).
    Snow,
}

impl Weather {
    /// Toutes les météos, dans l'ordre.
    pub const ALL: [Self; 6] = [
        Self::Clear,
        Self::Cloudy,
        Self::Rain,
        Self::Storm,
        Self::Fog,
        Self::Snow,
    ];

    /// Nom dans les fichiers et les outils (`"clear"`, `"rain"`…).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::Cloudy => "cloudy",
            Self::Rain => "rain",
            Self::Storm => "storm",
            Self::Fog => "fog",
            Self::Snow => "snow",
        }
    }

    /// Météo nommée `name` ; l'erreur liste les noms possibles.
    ///
    /// # Errors
    /// Nom inconnu.
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|w| w.name() == name)
            .ok_or_else(|| {
                format!(
                    "météo « {name} » inconnue ; météos possibles : {}",
                    Self::ALL.map(Self::name).join(", ")
                )
            })
    }

    /// Couverture nuageuse (0 = ciel bleu, 1 = couvert).
    #[must_use]
    pub fn cloud_cover(self) -> f32 {
        match self {
            Self::Clear => 0.15,
            Self::Cloudy => 0.7,
            Self::Rain => 0.9,
            Self::Storm => 1.0,
            Self::Fog => 0.6,
            Self::Snow => 0.85,
        }
    }

    /// Densité du brouillard (par mètre).
    #[must_use]
    pub fn fog_density(self) -> f32 {
        match self {
            Self::Clear => 0.0004,
            Self::Cloudy => 0.0008,
            Self::Rain => 0.003,
            Self::Storm => 0.005,
            Self::Fog => 0.03,
            Self::Snow => 0.006,
        }
    }

    /// Précipitations (0 = aucune, 1 = averse).
    #[must_use]
    pub fn precipitation(self) -> f32 {
        match self {
            Self::Rain => 0.6,
            Self::Storm => 1.0,
            Self::Snow => 0.7,
            _ => 0.0,
        }
    }
}

/// Saison : teinte de la végétation et durée du jour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Season {
    /// Printemps.
    Spring,
    /// Été.
    #[default]
    Summer,
    /// Automne.
    Autumn,
    /// Hiver.
    Winter,
}

impl Season {
    /// Toutes les saisons.
    pub const ALL: [Self; 4] = [Self::Spring, Self::Summer, Self::Autumn, Self::Winter];

    /// Nom dans les fichiers et les outils.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Spring => "spring",
            Self::Summer => "summer",
            Self::Autumn => "autumn",
            Self::Winter => "winter",
        }
    }

    /// Saison nommée `name` ; l'erreur liste les noms possibles.
    ///
    /// # Errors
    /// Nom inconnu.
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|s| s.name() == name)
            .ok_or_else(|| {
                format!(
                    "saison « {name} » inconnue ; saisons possibles : {}",
                    Self::ALL.map(Self::name).join(", ")
                )
            })
    }

    /// Couleur RGB (linéaire) multipliée au feuillage et à l'herbe.
    #[must_use]
    pub fn foliage_tint(self) -> [f32; 3] {
        match self {
            Self::Spring => [0.85, 1.15, 0.7],
            Self::Summer => [1.0, 1.0, 1.0],
            Self::Autumn => [2.3, 0.85, 0.25],
            Self::Winter => [0.8, 0.8, 0.75],
        }
    }

    /// Hauteur maximale du soleil (degrés) à midi.
    #[must_use]
    pub fn sun_max_elevation(self) -> f32 {
        match self {
            Self::Spring | Self::Autumn => 45.0,
            Self::Summer => 65.0,
            Self::Winter => 22.0,
        }
    }
}

/// Environnement d'une scène ou d'un serveur (une seule entité en porte un).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Environment {
    /// Heure (0 à 24).
    #[serde(default = "Environment::default_time")]
    pub time_of_day: f32,
    /// Durée d'une journée de jeu en secondes réelles (0 = heure figée).
    #[serde(default = "Environment::default_day_length")]
    pub day_length: f32,
    /// Météo.
    #[serde(default)]
    pub weather: Weather,
    /// Vent moyen (X, Z) en m/s, à 10 m du sol en terrain dégagé (mesure des stations météo).
    #[serde(default = "Environment::default_wind")]
    pub wind: [f32; 2],
    /// Saison.
    #[serde(default)]
    pub season: Season,
    /// Neige accumulée (0 à 1) : monte quand il neige, fond sinon.
    #[serde(default)]
    pub snow: f32,
    /// Force des rafales : 1 = naturelle, 0 = vent régulier.
    #[serde(default = "Environment::default_gusts")]
    pub gusts: f32,
    /// Rugosité du sol en mètres (0,0002 mer, 0,05 prairie, 1 forêt) : plus elle est grande,
    /// plus le vent est freiné près du sol et turbulent.
    #[serde(default = "Environment::default_roughness")]
    pub roughness: f32,
    /// Chemin parcouru par le vent (X, Z) en mètres : place les rafales. Avance seul.
    #[serde(default, skip_serializing_if = "is_still")]
    pub wind_drift: [f32; 2],
}

fn is_still(drift: &[f32; 2]) -> bool {
    *drift == [0.0; 2]
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            time_of_day: Self::default_time(),
            day_length: Self::default_day_length(),
            weather: Weather::Clear,
            wind: Self::default_wind(),
            season: Season::Summer,
            snow: 0.0,
            gusts: Self::default_gusts(),
            roughness: Self::default_roughness(),
            wind_drift: [0.0; 2],
        }
    }
}

impl Environment {
    /// Les rafales se répètent au bout de cette distance (m).
    pub const GUST_PERIOD: f32 = 1024.0;
    /// Neige accumulée par seconde quand il neige (couche complète en 2 min).
    pub const SNOW_RATE: f32 = 1.0 / 120.0;
    /// Fonte par seconde (4 min ; 3 fois plus lente en hiver).
    pub const MELT_RATE: f32 = 1.0 / 240.0;

    fn default_time() -> f32 {
        10.0
    }
    fn default_day_length() -> f32 {
        1440.0
    }
    fn default_wind() -> [f32; 2] {
        [2.0, 1.0]
    }
    fn default_gusts() -> f32 {
        1.0
    }
    fn default_roughness() -> f32 {
        0.05
    }

    /// Chemin du vent `seconds` secondes plus tard (ou plus tôt).
    #[must_use]
    pub fn drift_after(&self, seconds: f64) -> [f32; 2] {
        let period = f64::from(Self::GUST_PERIOD);
        std::array::from_fn(|i| {
            let d = f64::from(self.wind_drift[i]) + f64::from(self.wind[i]) * seconds;
            let d = d.rem_euclid(period) as f32;
            if d.is_finite() { d } else { 0.0 }
        })
    }

    /// Avance de `dt` secondes : heure, rafales, neige qui tombe ou fond. Déterministe.
    pub fn advance(&mut self, dt: f32) {
        self.wind_drift = self.drift_after(f64::from(dt));
        if self.day_length > 0.0 {
            self.time_of_day = (self.time_of_day + dt * 24.0 / self.day_length).rem_euclid(24.0);
        }
        if self.weather == Weather::Snow {
            self.snow = (self.snow + dt * Self::SNOW_RATE).min(1.0);
        } else {
            let melt = if self.season == Season::Winter {
                Self::MELT_RATE / 3.0
            } else {
                Self::MELT_RATE
            };
            self.snow = (self.snow - dt * melt).max(0.0);
        }
    }

    /// Température de l'air (K) selon la saison, l'heure et la météo : climat tempéré, le plus
    /// chaud vers 15 h.
    #[must_use]
    pub fn air_temperature(&self) -> f32 {
        let mean = match self.season {
            Season::Spring => 12.0,
            Season::Summer => 21.0,
            Season::Autumn => 13.0,
            Season::Winter => 5.0,
        };
        let swing = 5.0 * (1.0 - self.weather.cloud_cover() * 0.7);
        let hour = (self.time_of_day - 15.0) / 24.0 * std::f32::consts::TAU;
        let air = mean + swing * hour.cos();
        273.15
            + if self.weather == Weather::Snow {
                air.min(-1.0)
            } else {
                air
            }
    }

    /// Eau de pluie reçue par le sol (kg/(m².s)) : 10 mm/h sous l'averse la plus forte.
    #[must_use]
    pub fn rain_rate(&self) -> f32 {
        if self.weather == Weather::Snow {
            0.0
        } else {
            self.weather.precipitation() * 10.0 / 3600.0
        }
    }

    /// Direction de propagation du soleil (vers le bas le jour) selon l'heure et la saison.
    /// Le soleil se lève à l'est (+X) à 6 h et se couche à l'ouest à 18 h.
    #[must_use]
    pub fn sun_direction(&self) -> [f32; 3] {
        let angle = (self.time_of_day - 6.0) / 12.0 * std::f32::consts::PI;
        let max = self.season.sun_max_elevation().to_radians();
        let elevation = angle.sin() * max;
        let horizontal = angle.cos();
        // Vecteur du sol vers le soleil, puis inversé (propagation).
        let to_sun = [horizontal, elevation.sin().max(-0.4) * 1.0, -0.35];
        let len = (to_sun[0] * to_sun[0] + to_sun[1] * to_sun[1] + to_sun[2] * to_sun[2]).sqrt();
        [-to_sun[0] / len, -to_sun[1] / len, -to_sun[2] / len]
    }

    /// Hauteur du soleil, de −1 (minuit) à 1 (zénith).
    #[must_use]
    pub fn sun_height(&self) -> f32 {
        -self.sun_direction()[1]
    }
}

/// Type d'étendue d'eau.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaterKind {
    /// Océan / lac : vagues de Gerstner.
    #[default]
    Ocean,
    /// Rivière : courant dans la direction `flow`.
    River,
}

/// Étendue d'eau, ou d'un autre liquide réel, rectangulaire et centrée sur le `Transform3d` de
/// l'entité (hauteur = niveau). Couleur, reflet, flottaison et traînée viennent du liquide.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Water {
    /// Océan ou rivière.
    #[serde(default)]
    pub kind: WaterKind,
    /// Taille (X, Z) en mètres.
    pub size: [f32; 2],
    /// Hauteur des vagues en mètres (multipliée par le vent pour l'océan).
    #[serde(default = "Water::default_wave_height")]
    pub wave_height: f32,
    /// Direction et vitesse du courant (m/s, rivière).
    #[serde(default)]
    pub flow: [f32; 2],
    /// Liquide de la bibliothèque `se_matter` (`water`, `seawater`, `crude_oil_light`…).
    #[serde(default = "Water::default_liquid")]
    pub liquid: String,
    /// Profondeur en mètres : au-delà, plus rien ne flotte.
    #[serde(default = "Water::default_depth")]
    pub depth: f32,
    /// Couleur de l'eau profonde (RGB linéaire) imposée à la main. Absente : calculée depuis
    /// l'absorption et la diffusion du liquide.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[f32; 3]>,
}

impl Water {
    fn default_wave_height() -> f32 {
        0.6
    }
    fn default_liquid() -> String {
        "water".to_owned()
    }
    fn default_depth() -> f32 {
        50.0
    }
}

/// Herbe dense générée autour de la caméra sur une zone (aucune donnée par brin).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrassField {
    /// Taille (X, Z) de la zone en mètres, centrée sur le `Transform3d`.
    pub area: [f32; 2],
    /// Brins par mètre carré.
    #[serde(default = "GrassField::default_density")]
    pub density: f32,
    /// Hauteur moyenne des brins en mètres.
    #[serde(default = "GrassField::default_height")]
    pub height: f32,
    /// Rayon d'affichage autour de la caméra en mètres.
    #[serde(default = "GrassField::default_radius")]
    pub radius: f32,
    /// Couleur RGB (linéaire) de l'herbe en été.
    #[serde(default = "GrassField::default_color")]
    pub color: [f32; 3],
}

impl GrassField {
    fn default_density() -> f32 {
        40.0
    }
    fn default_height() -> f32 {
        0.5
    }
    fn default_radius() -> f32 {
        40.0
    }
    fn default_color() -> [f32; 3] {
        [0.16, 0.42, 0.08]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_wraps_and_snow_accumulates_then_melts() {
        let mut env = Environment {
            time_of_day: 23.0,
            day_length: 24.0,
            weather: Weather::Snow,
            ..Environment::default()
        };
        env.advance(2.0);
        assert!((env.time_of_day - 1.0).abs() < 1e-4, "{}", env.time_of_day);
        env.advance(60.0);
        assert!(env.snow > 0.45 && env.snow < 0.55, "{}", env.snow);
        env.weather = Weather::Clear;
        env.advance(1000.0);
        assert_eq!(env.snow, 0.0);
    }

    #[test]
    fn sun_is_up_at_noon_and_down_at_midnight() {
        let noon = Environment {
            time_of_day: 12.0,
            ..Environment::default()
        };
        let night = Environment {
            time_of_day: 0.0,
            ..Environment::default()
        };
        assert!(noon.sun_height() > 0.6, "{}", noon.sun_height());
        assert!(night.sun_height() < 0.0);
        let winter = Environment {
            season: Season::Winter,
            ..noon
        };
        assert!(winter.sun_height() < noon.sun_height());
    }

    #[test]
    fn names_round_trip_and_errors_list_choices() {
        for w in Weather::ALL {
            assert_eq!(Weather::parse(w.name()), Ok(w));
            let json = serde_json::to_string(&w).unwrap();
            assert_eq!(json, format!("\"{}\"", w.name()));
        }
        assert!(Weather::parse("grêle").unwrap_err().contains("storm"));
        assert!(Season::parse("été").unwrap_err().contains("summer"));
        let env: Environment = serde_json::from_str(r#"{"weather":"rain"}"#).unwrap();
        assert_eq!(env.weather, Weather::Rain);
    }
}
