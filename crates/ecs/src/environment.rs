//! Environnement (phase 22) : heure, météo, vent, saison, neige accumulée, plus l'eau et
//! l'herbe dense. L'[`Environment`] est décidé par le serveur et envoyé à tous les clients :
//! tout le monde voit la même météo à la même heure.

use crate::component::Component;
use glam::Vec3;
use se_astro::{Date, EPOCH, Ephemeris, Place, SkyView, sun_seen};
use serde::{Deserialize, Serialize};

use crate::Heavens;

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
    /// Phase 186 : ciel sans un seul nuage ([`Self::Clear`] en garde quelques-uns).
    Cloudless,
}

impl Weather {
    /// Toutes les météos, dans l'ordre.
    pub const ALL: [Self; 7] = [
        Self::Clear,
        Self::Cloudy,
        Self::Rain,
        Self::Storm,
        Self::Fog,
        Self::Snow,
        Self::Cloudless,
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
            Self::Cloudless => "cloudless",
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
            Self::Cloudless => 0.0,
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
            Self::Clear | Self::Cloudless => 0.0004,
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
    /// Ce que l'arrondi de `time_of_day` a laissé de côté : une journée de 24 h réelles dure 24 h.
    #[serde(default, skip_serializing_if = "crate::is_zero")]
    pub time_rest: f32,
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
    /// Date (phase 162). Présente : la saison, la hauteur du soleil et la durée du jour en
    /// découlent, et la neige suit le [`crate::Climate`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<YearClock>,
    /// Ciel réglé à la main (phase 211) : lumière des villes, soleil et lunes inventés.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heavens: Option<Heavens>,
}

fn is_still(drift: &[f32; 2]) -> bool {
    *drift == [0.0; 2]
}

/// Lieu réel (phase 211) : avec lui, le soleil, la lune et les étoiles sont ceux de ce lieu, à
/// cette date et à cette heure.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct RealPlace {
    /// Longitude (degrés, positive à l'est).
    pub longitude: f32,
    /// Avance de l'heure du jeu sur le temps universel (heures) : 1 à Paris l'hiver, 2 l'été.
    pub utc_offset: f32,
}

/// Date qui avance (phase 162).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct YearClock {
    /// Jours écoulés depuis le 1er janvier de l'an 0 : années de 365 jours, ou vrai calendrier
    /// avec ses 29 février quand `place` est donné.
    pub day: f64,
    /// Durée réelle (s) d'un jour de calendrier ; 0 : date figée. Réglée à part de
    /// `day_length`, pour voir passer les saisons sans que le soleil tourne à toute vitesse.
    pub seconds_per_day: f32,
    /// Latitude (degrés, positive au nord).
    pub latitude: f32,
    /// Lieu réel (phase 211) ; absent : soleil à l'heure solaire, sans longitude.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<RealPlace>,
}

impl Default for YearClock {
    fn default() -> Self {
        Self {
            day: 105.0,
            seconds_per_day: 1440.0,
            latitude: 46.0,
            place: None,
        }
    }
}

impl YearClock {
    /// Jours d'une année (en moyenne, avec le vrai calendrier).
    pub const DAYS: f64 = 365.0;

    /// Date du vrai calendrier, si un lieu réel est choisi.
    #[must_use]
    pub fn date(&self) -> Option<Date> {
        self.place
            .map(|_| Date::from_number(self.day.floor() as i64))
    }

    /// Choisit un jour du vrai calendrier et un lieu réel.
    pub fn go_to_place(&mut self, date: Date, place: Place, utc_offset: f64) {
        self.day = date.number() as f64;
        self.latitude = place.latitude as f32;
        self.place = Some(RealPlace {
            longitude: place.longitude as f32,
            utc_offset: utc_offset as f32,
        });
    }

    /// Année.
    #[must_use]
    pub fn year(&self) -> i64 {
        self.date().map_or_else(
            || (self.day / Self::DAYS).floor() as i64,
            |d| i64::from(d.year),
        )
    }

    /// Le jour `day` de l'année (0 à 364, sans 29 février) de l'année `year`, compté comme `day`.
    #[must_use]
    pub fn day_number(&self, year: i64, day: u32) -> f64 {
        if self.place.is_none() {
            return year as f64 * Self::DAYS + f64::from(day);
        }
        let year = year as i32;
        let first = Date {
            year,
            month: 1,
            day: 1,
        };
        // Après le 28 février, une année bissextile a un jour d'avance.
        let leap = Date::year_days(year) - 365;
        (first.number() + i64::from(day + if day >= 59 { leap } else { 0 })) as f64
    }

    /// Jour de l'année (0 à 365). Une année bissextile est ramenée à 365 jours : les saisons
    /// tombent toujours au même endroit.
    #[must_use]
    pub fn day_of_year(&self) -> f32 {
        if let Some(date) = self.date() {
            let into = f64::from(date.day_of_year()) + self.day.rem_euclid(1.0);
            return (into * Self::DAYS / f64::from(Date::year_days(date.year))) as f32;
        }
        self.day.rem_euclid(Self::DAYS) as f32
    }

    /// Lieu et instant (jour julien, temps universel) à `hour`, si un lieu réel est choisi.
    #[must_use]
    pub fn moment(&self, hour: f64) -> Option<(Place, f64)> {
        let real = self.place?;
        let place = Place {
            latitude: f64::from(self.latitude),
            longitude: f64::from(real.longitude),
        };
        let hour = hour - f64::from(real.utc_offset);
        Some((place, EPOCH + self.day.floor() + hour / 24.0))
    }

    /// Jour de l'année vu du nord : au sud, les saisons sont décalées de six mois.
    #[must_use]
    pub fn northern_day(&self) -> f32 {
        let shift = if self.latitude < 0.0 { 182.5 } else { 0.0 };
        (self.day_of_year() + shift).rem_euclid(Self::DAYS as f32)
    }

    /// Inclinaison du soleil (radians) ce jour-là (Allen et al., FAO-56, équation 24).
    #[must_use]
    pub fn declination(&self) -> f32 {
        0.409 * (std::f32::consts::TAU / 365.0 * (self.day_of_year() + 1.0) - 1.39).sin()
    }

    /// Saison astronomique.
    #[must_use]
    pub fn season(&self) -> Season {
        match self.northern_day() {
            d if d < 79.0 => Season::Winter,
            d if d < 171.0 => Season::Spring,
            d if d < 265.0 => Season::Summer,
            d if d < 354.0 => Season::Autumn,
            _ => Season::Winter,
        }
    }

    /// Avance la date jusqu'au cœur de `season` (rien si on y est déjà).
    pub fn go_to(&mut self, season: Season) {
        if self.season() == season {
            return;
        }
        let heart = match season {
            Season::Winter => 25.0,
            Season::Spring => 130.0,
            Season::Summer => 210.0,
            Season::Autumn => 300.0,
        };
        self.day += (heart - f64::from(self.northern_day())).rem_euclid(Self::DAYS);
    }

    /// Hauteur du soleil (sinus) à `hour`.
    #[must_use]
    pub fn sun_height(&self, hour: f32) -> f32 {
        if self.place.is_some() {
            return self.to_sun(hour)[1];
        }
        let (lat, dec) = (self.latitude.to_radians(), self.declination());
        let angle = (hour - 12.0) * std::f32::consts::PI / 12.0;
        lat.sin() * dec.sin() + lat.cos() * dec.cos() * angle.cos()
    }

    /// Vecteur unité du sol vers le soleil (X à l'est, Z au sud).
    #[must_use]
    pub fn to_sun(&self, hour: f32) -> [f32; 3] {
        if let Some((place, ut)) = self.moment(f64::from(hour)) {
            return sun_seen(place, ut).apparent().as_vec3().to_array();
        }
        let (lat, dec) = (self.latitude.to_radians(), self.declination());
        let angle = (hour - 12.0) * std::f32::consts::PI / 12.0;
        [
            -dec.cos() * angle.sin(),
            self.sun_height(hour),
            lat.sin() * dec.cos() * angle.cos() - lat.cos() * dec.sin(),
        ]
    }

    /// Teinte du feuillage, continue d'un jour à l'autre (végétation sans [`crate::Planting`]).
    #[must_use]
    pub fn foliage_tint(&self) -> [f32; 3] {
        // Milieu de chaque palier de la phase 22, avec un vert d'été qui dure.
        const KEYS: [(f32, Season); 7] = [
            (0.0, Season::Winter),
            (70.0, Season::Winter),
            (125.0, Season::Spring),
            (180.0, Season::Summer),
            (255.0, Season::Summer),
            (300.0, Season::Autumn),
            (345.0, Season::Winter),
        ];
        let day = self.northern_day();
        let next = KEYS.iter().position(|k| k.0 > day).unwrap_or(KEYS.len());
        let (from, a) = KEYS[next.saturating_sub(1)];
        let (to, b) = KEYS.get(next).copied().unwrap_or((365.0, Season::Winter));
        let t = ((day - from) / (to - from)).clamp(0.0, 1.0);
        let t = t * t * (3.0 - 2.0 * t);
        let (a, b) = (a.foliage_tint(), b.foliage_tint());
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
    }
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            time_of_day: Self::default_time(),
            time_rest: 0.0,
            day_length: Self::default_day_length(),
            weather: Weather::Clear,
            wind: Self::default_wind(),
            season: Season::Summer,
            snow: 0.0,
            gusts: Self::default_gusts(),
            roughness: Self::default_roughness(),
            wind_drift: [0.0; 2],
            year: None,
            heavens: None,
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
            let hours = f64::from(dt) * 24.0 / f64::from(self.day_length);
            crate::add_exact(&mut self.time_of_day, &mut self.time_rest, hours);
        }
        let midnights = (self.time_of_day / 24.0).floor();
        self.time_of_day = self.time_of_day.rem_euclid(24.0);
        if let Some(year) = &mut self.year {
            if year.place.is_some() && year.seconds_per_day == self.day_length {
                // L'heure mène la date : elle change à minuit pile, sinon la lune sauterait
                // d'un jour.
                if self.day_length > 0.0 {
                    let hour = f64::from(self.time_of_day) / 24.0;
                    year.day = year.day.floor() + f64::from(midnights) + hour;
                }
            } else if year.seconds_per_day > 0.0 {
                year.day += f64::from(dt / year.seconds_per_day);
            }
            // La neige est calculée par le climat (crate `se_seasons`), s'il y en a un.
            self.season = year.season();
            return;
        }
        self.settle_snow(dt);
    }

    /// Neige qui tombe ou fond pendant `dt` secondes, sans [`crate::Climate`]. [`Self::advance`]
    /// s'en charge tant qu'il n'y a pas de date.
    pub fn settle_snow(&mut self, dt: f32) {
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
        if let Some(year) = &self.year {
            return year.to_sun(self.time_of_day).map(|v| -v);
        }
        let angle = (self.time_of_day - 6.0) / 12.0 * std::f32::consts::PI;
        let max = self.season.sun_max_elevation().to_radians();
        let elevation = angle.sin() * max;
        let horizontal = angle.cos();
        // Vecteur du sol vers le soleil, puis inversé (propagation).
        let to_sun = [horizontal, elevation.sin().max(-0.4) * 1.0, -0.35];
        let len = (to_sun[0] * to_sun[0] + to_sun[1] * to_sun[1] + to_sun[2] * to_sun[2]).sqrt();
        [-to_sun[0] / len, -to_sun[1] / len, -to_sun[2] / len]
    }

    /// Lieu et instant réels (jour julien, temps universel), s'il y en a (phase 211).
    #[must_use]
    pub fn moment(&self) -> Option<(Place, f64)> {
        let hour = f64::from(self.time_of_day) + f64::from(self.time_rest);
        self.year.and_then(|y| y.moment(hour))
    }

    /// Tout le ciel du lieu réel : lune, planètes, étoiles, éclipses. Une dizaine de
    /// microsecondes de calcul.
    #[must_use]
    pub fn real_sky(&self) -> Option<SkyView> {
        let (place, ut) = self.moment()?;
        Some(SkyView::new(&Ephemeris::at(ut), place, ut))
    }

    /// Où se trouve une lune inventée : direction, et direction du soleil (unitaires, vers
    /// l'astre). Elle suit le chemin du soleil, en retard selon son âge.
    #[must_use]
    pub fn invented_moon(&self, moon: &crate::Moon) -> [[f32; 3]; 2] {
        // Sans date : la mi-juillet, comme les étoiles.
        let clock = self.year.unwrap_or(YearClock {
            day: 195.0,
            ..YearClock::default()
        });
        // Heure du soleil : celle de l'horloge, corrigée de la longitude.
        let ahead = (clock.place).map_or(0.0, |p| p.longitude / 15.0 - p.utc_offset);
        let hour = self.time_of_day + ahead;
        let day = self.year.map_or(0.0, |y| y.day.floor());
        let age = moon.age(day + f64::from(hour) / 24.0);
        let path = |age: f64| {
            let there = YearClock {
                day: f64::from(clock.day_of_year()) + age * YearClock::DAYS,
                place: None,
                ..clock
            };
            there.to_sun(hour - (age * 24.0) as f32)
        };
        let lean = moon.tilt.to_radians() * (age as f32 * 1.085 * std::f32::consts::TAU).sin();
        let [x, y, z] = path(age);
        let (s, c) = lean.sin_cos();
        [[x, y * c - z * s, y * s + z * c], path(0.0)]
    }

    /// Hauteur du soleil, de −1 (minuit) à 1 (zénith).
    #[must_use]
    pub fn sun_height(&self) -> f32 {
        -self.sun_direction()[1]
    }
}

impl Environment {
    /// Teinte RGB du feuillage : continue si la date avance, par paliers sinon.
    #[must_use]
    pub fn foliage_tint(&self) -> [f32; 3] {
        self.year
            .map_or_else(|| self.season.foliage_tint(), |y| y.foliage_tint())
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

/// Sillage d'un bateau (phase 168) : écrit à chaque tick par la simulation, jamais enregistré.
#[derive(Component, Debug, Clone, Copy, PartialEq, Default)]
pub struct Wake {
    /// Centre de la flottaison (m, monde).
    pub position: Vec3,
    /// Vitesse (m/s, monde).
    pub velocity: Vec3,
    /// Vitesse de virage (rad/s, positive vers la gauche).
    pub turn: f32,
    /// Longueur, tirant d'eau et largeur (m).
    pub size: Vec3,
    /// Volume d'eau déplacé (m³).
    pub volume: f32,
    /// Longueur du sillage déjà formé (m).
    pub reach: f32,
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
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// Sol en pente ou zone de forme libre : sans lui, la zone est plate et pleine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<GrassGround>,
}

/// Carte du sol d'un [`GrassField`] : l'herbe suit le relief et s'arrête au bord d'une route.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrassGround {
    /// Image PNG des assets, étirée sur toute la zone (colonnes : X, lignes : Z). Rouge et vert :
    /// hauteur du sol sur 16 bits (rouge = poids fort) ; bleu : herbe, de 0 (rien) à 255 (pleine).
    pub map: String,
    /// Hauteur (m, depuis le `Transform3d`) où rouge et vert valent 0.
    pub low: f32,
    /// Hauteur (m, depuis le `Transform3d`) où rouge et vert valent 65 535.
    pub high: f32,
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
    fn the_date_moves_forward_to_a_season() {
        for latitude in [46.0, -35.0] {
            let mut clock = YearClock {
                latitude,
                ..YearClock::default()
            };
            for season in [
                Season::Winter,
                Season::Autumn,
                Season::Spring,
                Season::Summer,
            ] {
                let before = clock.day;
                clock.go_to(season);
                assert_eq!(clock.season(), season);
                assert!(clock.day > before && clock.day < before + YearClock::DAYS);
                let there = clock.day;
                clock.go_to(season);
                assert_eq!(clock.day, there);
            }
        }
    }

    #[test]
    fn a_dated_year_moves_the_sun_and_the_leaves_without_a_jump() {
        let mut env = Environment {
            time_of_day: 12.0,
            day_length: 0.0,
            year: Some(YearClock {
                day: 0.0,
                seconds_per_day: 1.0,
                latitude: 46.0,
                ..YearClock::default()
            }),
            ..Environment::default()
        };
        let mut seen = Vec::new();
        for _ in 0..730 {
            let (sun, tint) = (env.sun_height(), env.foliage_tint());
            env.advance(1.0);
            assert!((env.sun_height() - sun).abs() < 0.01);
            for (a, b) in tint.iter().zip(env.foliage_tint()) {
                assert!((a - b).abs() < 0.06, "{:?}", env.year);
            }
            if seen.last() != Some(&env.season) {
                seen.push(env.season);
            }
        }
        use Season::{Autumn, Spring, Summer, Winter};
        assert_eq!(
            seen,
            [
                Winter, Spring, Summer, Autumn, Winter, Spring, Summer, Autumn, Winter
            ]
        );
        // Solstices à 46° : 90 − 46 ± 23,4 degrés.
        let noon = |day: f64| {
            YearClock {
                day,
                ..env.year.unwrap()
            }
            .sun_height(12.0)
            .asin()
        };
        assert!((noon(172.0).to_degrees() - 67.4).abs() < 0.5);
        assert!((noon(355.0).to_degrees() - 20.6).abs() < 0.5);
        // Au sud, l'été est en janvier.
        let south = YearClock {
            day: 15.0,
            latitude: -34.0,
            ..env.year.unwrap()
        };
        assert_eq!(south.season(), Summer);
    }

    /// Phase 211 : l'heure et la date passent minuit ensemble, 29 février compris.
    #[test]
    fn a_real_place_keeps_the_true_calendar() {
        let mut clock = YearClock {
            seconds_per_day: 240.0,
            ..YearClock::default()
        };
        let lyon = Place {
            latitude: 45.76,
            longitude: 4.84,
        };
        clock.go_to_place(Date::parse("2028-02-28").unwrap(), lyon, 1.0);
        let mut env = Environment {
            time_of_day: 23.0,
            day_length: 240.0,
            year: Some(clock),
            ..Environment::default()
        };
        let mut before = env.real_sky().unwrap().moon.direction;
        let mut seen = vec![];
        for _ in 0..600 {
            env.advance(1.0);
            let moon = env.real_sky().unwrap().moon.direction;
            // Une seconde de jeu vaut ici six minutes : 1,5° de ciel.
            assert!(moon.angle_between(before).to_degrees() < 1.7, "{env:?}");
            before = moon;
            let date = env.year.unwrap().date().unwrap();
            if seen.last() != Some(&date) {
                seen.push(date);
            }
        }
        let days: Vec<_> = seen.iter().map(|d| (d.month, d.day)).collect();
        assert_eq!(days, [(2, 28), (2, 29), (3, 1), (3, 2)]);
        // Midi solaire à Lyon le 24 décembre : 12 h 41, soleil à 20,8°.
        clock.go_to_place(Date::parse("2026-12-24").unwrap(), lyon, 1.0);
        let height = clock.sun_height(12.68).asin().to_degrees();
        assert!((height - 20.87).abs() < 0.1, "{height}");
        assert!(clock.sun_height(12.68) > clock.sun_height(12.3));
        assert!(clock.sun_height(12.68) > clock.sun_height(13.0));
        let day = clock.day_number(clock.year(), 357);
        assert_eq!((day, clock.season()), (clock.day, Season::Winter));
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

    /// Une journée de 24 h réelles dure 24 h, jour et soir compris.
    #[test]
    fn a_real_time_day_lasts_a_real_day() {
        let mut env = Environment {
            time_of_day: 0.0,
            day_length: 86_400.0,
            ..Environment::default()
        };
        for hour in 1..24 {
            for _ in 0..20 * 3600 {
                env.advance(0.05);
            }
            let late = (env.time_of_day - hour as f32) * 3600.0;
            assert!(late.abs() < 2.0, "{hour} h : {late} s d'écart");
        }
    }
}
