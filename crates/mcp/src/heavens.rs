//! Phase 211 : outils MCP du ciel exact (lieu et date réels, astres visibles, mondes inventés).
//!
//! Tout est dans le composant `Environment` : chaque écriture passe par une commande annulable,
//! et tous les joueurs voient le même ciel.

use glam::{DVec3, Vec3};
use se_astro::cities::City;
use se_astro::{
    Date, Ephemeris, PLANETS, Place, SkyView, moon_phase_name, moonlight, planet_magnitude,
    rise_and_set, showers, stars,
};
use se_ecs::{Environment, Heavens, Moon, RealPlace};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::environment::number;
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Noms des outils de ce module (groupe « ciel exact » du catalogue).
pub(crate) const TOOLS: &[&str] = &["place_sky", "visible_sky", "set_heavens"];

/// Étoiles nommées au plus dans une réponse, des plus brillantes aux plus faibles.
const NAMED: usize = 25;

pub(crate) fn defs() -> Vec<ToolDef> {
    let part = json!({ "type": "number", "minimum": 0, "maximum": 1 });
    let color = json!({
        "type": "array", "items": part, "minItems": 3, "maxItems": 3
    });
    let place = json!({
        "city": { "type": "string", "description": "ville connue, avec ou sans accents (Lyon, Montréal, Tokyo…)" },
        "latitude": { "type": "number", "minimum": -90, "maximum": 90 },
        "longitude": { "type": "number", "minimum": -180, "maximum": 180, "description": "positive à l'est" },
        "utc_offset": { "type": "number", "minimum": -12, "maximum": 14, "description": "heures d'avance sur le temps universel ; déduit de la longitude s'il manque" },
        "date": { "type": "string", "description": "AAAA-MM-JJ" },
        "hour": { "type": "number", "minimum": 0, "maximum": 24, "description": "heure de la montre sur place, 21.5 = 21 h 30" }
    });
    let mut placed = place.clone();
    placed["city_light"] = part.clone();
    placed["day_length"] = json!({ "type": "number", "minimum": 0 });
    vec![
        ToolDef {
            name: "place_sky",
            description: "Met la scène sous le vrai ciel d'un lieu, d'une date et d'une heure : soleil, lune et sa phase, planètes, étoiles, éclipses et étoiles filantes sont à leur place exacte (1950 à 2100), et la saison suit. Une ville (`city`) et une `date` suffisent ; sinon `latitude` et `longitude`. L'heure d'été est comptée pour les villes. `city_light` (0 à 1) : lumière des villes dans le ciel, 0 pour une campagne noire ; par défaut, celle de la ville choisie. `day_length` : durée d'une journée (s), 86400 pour le temps réel, 0 pour figer. Renvoie les astres visibles, avec pour chacun la `direction` à regarder. Annulable.",
            schema: object(placed, &[]),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "visible_sky",
            description: "Dit ce qu'on voit à l'œil nu dans le ciel : soleil, lune (phase, part éclairée), planètes, étoiles nommées, constellations, étoiles filantes, avec hauteur et azimut (degrés, 0 au nord, 90 à l'est) et `direction` ; levers et couchers du soleil et de la lune, éclipse en cours. Sans argument : le ciel de la scène. Avec `city` ou `latitude` et `longitude`, `date`, `hour` : un autre lieu ou un autre moment, sans rien changer à la scène.",
            schema: object(place, &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "set_heavens",
            description: "Règle le ciel d'un monde inventé, ou la lumière des villes. `city_light` (0 à 1), `stars` (éclat des étoiles, 1 = le vrai), `sun_size` (diamètre en degrés, 0.533 pour le nôtre), `sun_color` ([r, v, b]), `sun_power` (1 = le nôtre). `moons` : une ou deux lunes, qui remplacent la nôtre ; pour chacune `size` (degrés, 0.52), `color`, `period` (jours d'une pleine lune à l'autre), `phase` (âge au jour 0 : 0 nouvelle, 0.5 pleine), `tilt` (degrés) ; [] retire les lunes inventées. `earth: true` : revenir au ciel de la Terre. La longueur du jour se règle avec `set_time_of_day`. Annulable.",
            schema: object(
                json!({
                    "city_light": part,
                    "stars": { "type": "number", "minimum": 0, "maximum": 10 },
                    "sun_size": { "type": "number", "minimum": 0.05, "maximum": 20 },
                    "sun_color": color,
                    "sun_power": { "type": "number", "minimum": 0, "maximum": 10 },
                    "moons": {
                        "type": "array", "maxItems": 2,
                        "items": {
                            "type": "object",
                            "properties": {
                                "size": { "type": "number", "minimum": 0.05, "maximum": 40 },
                                "color": color,
                                "period": { "type": "number", "minimum": 0.1, "maximum": 10000 },
                                "phase": part,
                                "tilt": { "type": "number", "minimum": 0, "maximum": 90 }
                            }
                        }
                    },
                    "earth": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
    ]
}

fn text<'a>(args: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(v) => Err(format!("argument « {key} » : texte attendu, reçu {v}")),
    }
}

fn between(
    args: &Map<String, Value>,
    key: &str,
    low: f32,
    high: f32,
) -> Result<Option<f32>, String> {
    let value = number(args, key)?;
    if let Some(v) = value
        && !(low..=high).contains(&v)
    {
        return Err(format!(
            "argument « {key} » : {v}, de {low} à {high} attendu"
        ));
    }
    Ok(value)
}

/// Applique à `env` le lieu, la date et l'heure demandés. Renvoie la ville choisie.
fn go(env: &mut Environment, args: &Map<String, Value>) -> Result<Option<&'static City>, String> {
    let city = text(args, "city")?.map(City::find).transpose()?;
    let latitude = between(args, "latitude", -90.0, 90.0)?;
    let longitude = between(args, "longitude", -180.0, 180.0)?;
    let offset = between(args, "utc_offset", -12.0, 14.0)?;
    let mut clock = env.year.unwrap_or_default();
    let known = clock.place.map(|real| {
        (
            f64::from(clock.latitude),
            f64::from(real.longitude),
            f64::from(real.utc_offset),
        )
    });
    // La ville déjà choisie garde son heure d'été quand la date change.
    let same = |c: &&City| {
        let at = c.place();
        known.is_some_and(|(la, lo, _)| {
            (la - at.latitude).abs() < 1e-4 && (lo - at.longitude).abs() < 1e-4
        })
    };
    let moved = latitude.is_some() || longitude.is_some();
    let city = match (city, moved) {
        (Some(_), true) => {
            return Err("donner `city`, ou `latitude` et `longitude`, pas les deux".into());
        }
        (None, false) => se_astro::cities::CITIES.iter().find(same),
        (city, _) => city,
    };
    let place = match (city, latitude, longitude, known) {
        (Some(city), ..) => city.place(),
        (None, Some(latitude), Some(longitude), _) => Place {
            latitude: f64::from(latitude),
            longitude: f64::from(longitude),
        },
        (None, None, None, Some((latitude, longitude, _))) => Place {
            latitude,
            longitude,
        },
        (None, None, None, None) => {
            return Err(
                "aucun lieu : donner `city` (ex. Lyon), ou `latitude` et `longitude`".into(),
            );
        }
        _ => return Err("donner `latitude` et `longitude` ensemble (degrés)".into()),
    };
    let date = match text(args, "date")? {
        Some(date) => Date::parse(date)?,
        // Sans date : celle de la scène, ou une belle nuit d'été.
        None => match clock.date() {
            Some(date) => date,
            None => Date::new(2026, 7, 15)?,
        },
    };
    let offset = match (offset, city, known) {
        (Some(offset), ..) => f64::from(offset),
        (None, Some(city), _) => city.utc_offset(date),
        (None, None, Some((.., offset))) if !moved => offset,
        _ => (place.longitude / 15.0).round(),
    };
    clock.go_to_place(date, place, offset);
    if let Some(hour) = between(args, "hour", 0.0, 24.0)? {
        env.time_of_day = hour.min(23.9999);
        env.time_rest = 0.0;
    }
    env.season = clock.season();
    env.year = Some(clock);
    Ok(city)
}

fn round(v: f64, digits: i32) -> f64 {
    let k = 10f64.powi(digits);
    (v * k).round() / k
}

/// Heure de la montre (« 07 h 21 ») d'un instant.
fn watch(ut: f64, real: RealPlace) -> String {
    let days = ut + 0.5 + f64::from(real.utc_offset) / 24.0;
    let minutes = (days.rem_euclid(1.0) * 1440.0).round() as u32 % 1440;
    format!("{:02} h {:02}", minutes / 60, minutes % 60)
}

/// Point cardinal le plus proche d'un azimut.
fn toward(azimuth: f64) -> &'static str {
    const NAMES: [&str; 8] = [
        "nord",
        "nord-est",
        "est",
        "sud-est",
        "sud",
        "sud-ouest",
        "ouest",
        "nord-ouest",
    ];
    NAMES[(azimuth / 45.0).round() as usize % 8]
}

fn at(direction: DVec3) -> Value {
    let height = direction.y.clamp(-1.0, 1.0).asin().to_degrees();
    let azimuth = direction
        .x
        .atan2(-direction.z)
        .to_degrees()
        .rem_euclid(360.0);
    json!({
        "height": round(height, 2),
        "azimuth": round(azimuth, 2),
        "toward": toward(azimuth),
        "direction": direction.to_array().map(|v| round(v, 4)),
    })
}

fn named(name: &str, direction: DVec3) -> Value {
    let mut value = at(direction);
    value["name"] = json!(name);
    value
}

/// Magnitude des étoiles les plus faibles visibles au zénith : la lune, les villes et le
/// crépuscule en effacent.
fn faintest(sun_height: f64, moon_lux: f64, town: f32) -> f64 {
    // Lueur du ciel sans lune à la campagne, et d'une métropole (lux).
    let glow = 1.0 + (moon_lux + 0.05 * f64::from(town)) / 0.0012;
    let night = 6.5 - 1.3 * glow.log10();
    // Au coucher du soleil seule Vénus perce ; à 6° dessous, les étoiles de première grandeur.
    let dusk = -4.0 - 0.85 * sun_height;
    night.min(if sun_height > 0.0 { -5.0 } else { dusk })
}

/// Ce que l'air retire (magnitudes) à un astre, de plus qu'au zénith.
fn dimmed(height: f64) -> f64 {
    let up = height.max(0.0).to_radians().sin();
    0.2 * (1.0 / (up + 0.025 * (-11.0 * up).exp()) - 1.0)
}

fn invented(env: &Environment, moon: &Moon) -> Value {
    let [direction, to_sun] = env.invented_moon(moon).map(Vec3::from);
    let mut value = named("lune", direction.as_dvec3());
    value["lit"] = json!(round(f64::from(0.5 * (1.0 - direction.dot(to_sun))), 3));
    value["visible"] = json!(direction.y > 0.0);
    value
}

/// Ciel de cet environnement, avec sa phrase de résumé.
fn describe(env: &Environment) -> Result<(Value, String), String> {
    let own = env.heavens.unwrap_or_default();
    let moons: Vec<Value> = (own.moons.iter().flatten())
        .map(|m| invented(env, m))
        .collect();
    let (Some((place, ut)), Some(real), Some(date)) = (
        env.moment(),
        env.year.and_then(|y| y.place),
        env.year.and_then(|y| y.date()),
    ) else {
        if moons.is_empty() {
            return Err(
                "ce ciel n'a pas de lieu réel : place_sky le choisit, ou donner ici `city` et `date`"
                    .into(),
            );
        }
        let summary = format!("ciel inventé, {} lune(s)", moons.len());
        return Ok((json!({ "moons": moons }), summary));
    };
    let sky = Ephemeris::at(ut);
    let view = SkyView::new(&sky, place, ut);
    let sun_height = view.sun.height();
    let ours = moons.is_empty();
    let moon_up = view.moon.apparent().y > 0.0;
    let moon_lux = if ours && moon_up {
        moonlight(view.moon_phase_angle, view.moon.distance)
            * view.moon.height().to_radians().sin().max(0.0)
            * (1.0 - view.moon_shaded())
    } else {
        0.0
    };
    let limit = faintest(sun_height, moon_lux, own.town);
    let seen = |magnitude: f64, d: DVec3| {
        let height = d.y.clamp(-1.0, 1.0).asin().to_degrees();
        height > 0.0 && magnitude + dimmed(height) < limit
    };

    let mut sun = at(view.sun.apparent());
    sun["visible"] = json!(view.sun.apparent().y > 0.0);
    let times = |crossings: se_astro::RiseSet| {
        json!({
            "rise": crossings.rise.time().map(|t| watch(t, real)),
            "set": crossings.set.time().map(|t| watch(t, real)),
        })
    };
    // Les levers et couchers de ce jour, à l'heure de la montre.
    let midnight = ut - f64::from(env.time_of_day) / 24.0;
    let sun_times = times(rise_and_set(place, midnight, |v| v.sun));
    sun["rise"] = sun_times["rise"].clone();
    sun["set"] = sun_times["set"].clone();
    if view.sun_shown < 0.999 && sun_height > 0.0 {
        sun["eclipse"] = json!(round(1.0 - view.sun_shown, 3));
    }

    let phase = moon_phase_name(view.moon_lit, sky.moon_waxes());
    let mut moon = at(view.moon.apparent());
    let moon_times = times(rise_and_set(place, midnight, |v| v.moon));
    moon["visible"] = json!(moon_up && view.moon_lit > 0.01);
    moon["phase"] = json!(phase);
    moon["lit"] = json!(round(view.moon_lit, 3));
    moon["rise"] = moon_times["rise"].clone();
    moon["set"] = moon_times["set"].clone();
    if view.moon_shaded() > 0.001 {
        moon["eclipse"] = json!(round(view.moon_shaded(), 3));
    }

    let planets: Vec<Value> = (PLANETS.iter().zip(view.planets))
        .filter_map(|(planet, body)| {
            let magnitude = planet_magnitude(&sky, *planet);
            seen(magnitude, body.apparent()).then(|| {
                let mut value = named(planet.name(), body.apparent());
                value["magnitude"] = json!(round(magnitude, 1));
                value
            })
        })
        .collect();
    let stars_seen: Vec<Value> = (stars::catalogue().iter())
        .filter(|s| !s.name.is_empty())
        .filter_map(|star| {
            let direction = (view.stars * star.direction).normalize();
            seen(f64::from(star.magnitude), direction).then(|| {
                let mut value = named(star.name, direction);
                value["magnitude"] = json!(round(f64::from(star.magnitude), 2));
                value
            })
        })
        .take(NAMED)
        .collect();
    // Leurs étoiles principales sont de magnitude 2 à 3.
    let figures: Vec<Value> = (stars::CONSTELLATIONS.iter())
        .filter_map(|figure| {
            let [ra, dec] = figure.center;
            let direction = view.stars * stars::direction(ra, dec);
            (limit > 2.5 && direction.y > 0.2).then(|| named(figure.name, direction))
        })
        .collect();
    let meteors: Vec<Value> = showers::active(sky.sun_longitude())
        .map(|(shower, rate)| {
            let up = (view.stars * shower.direction()).y.max(0.0);
            json!({ "name": shower.name, "per_hour": (rate * up).round() })
        })
        .collect();

    let names: Vec<&str> = (planets.iter())
        .filter_map(|p| p["name"].as_str())
        .collect();
    let hours = f64::from(env.time_of_day);
    let mut summary = format!(
        "{:02}/{:02}/{} à {:02} h {:02} : ",
        date.day,
        date.month,
        date.year,
        hours.floor(),
        ((hours.fract() * 60.0).floor() as u32).min(59)
    );
    summary += if sun_height > -0.3 { "jour" } else { "nuit" };
    if ours {
        summary += &format!(", {phase} {}", if moon_up { "levée" } else { "couchée" });
    }
    if !names.is_empty() {
        summary += &format!(", {}", names.join(", "));
    }
    summary += &format!(", {} constellation(s)", figures.len());

    let mut value = json!({
        "place": { "latitude": place.latitude, "longitude": place.longitude, "utc_offset": real.utc_offset },
        "date": format!("{:04}-{:02}-{:02}", date.year, date.month, date.day),
        "hour": round(hours, 3),
        "sun": sun,
        "planets": planets,
        "stars": stars_seen,
        "constellations": figures,
        "shooting_stars": meteors,
        "faintest_magnitude": round(limit, 1),
        "city_light": own.town,
    });
    if ours {
        value["moon"] = moon;
    } else {
        value["moons"] = json!(moons);
    }
    Ok((value, summary))
}

fn moon_of(value: &Value) -> Result<Moon, String> {
    serde_json::from_value(value.clone())
        .map_err(|e| format!("lune {value} : {e} ; réglages : size, color, period, phase, tilt"))
}

impl ToolContext<'_> {
    fn place_sky(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let mut env = self.environment().map(|(_, env)| env).unwrap_or_default();
        let city = go(&mut env, args)?;
        let light = between(args, "city_light", 0.0, 1.0)?;
        // Une autre ville a sa propre lumière ; la même garde celle qu'on lui a réglée.
        let named = args.contains_key("city") || args.contains_key("latitude");
        if let Some(town) = light.or_else(|| named.then(|| city.map_or(0.0, City::glow) as f32))
            && town != env.heavens.unwrap_or_default().town
        {
            env.heavens.get_or_insert_default().town = town;
        }
        if let Some(length) = between(args, "day_length", 0.0, 1e7)? {
            env.day_length = length;
        }
        if let Some(year) = &mut env.year {
            // L'heure mène la date.
            year.seconds_per_day = env.day_length;
        }
        let (value, summary) = describe(&env)?;
        self.edit_environment(client, "place_sky", |old| *old = env)?;
        let whose = city.map_or("ciel réel", |c| c.name);
        Ok((vec![json_text(&value)], format!("{whose}, {summary}")))
    }

    fn visible_sky(&mut self, args: &Map<String, Value>) -> Out {
        let mut env = self.environment().map(|(_, env)| env).unwrap_or_default();
        if !args.is_empty() {
            go(&mut env, args)?;
        }
        let (value, summary) = describe(&env)?;
        Ok((vec![json_text(&value)], summary))
    }

    fn set_heavens(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let env = self.environment().map(|(_, env)| env).unwrap_or_default();
        let earth = args.get("earth") == Some(&Value::Bool(true));
        let mut sky = env.heavens.filter(|_| !earth).unwrap_or_default();
        for (key, field) in [
            ("city_light", &mut sky.town),
            ("stars", &mut sky.stars),
            ("sun_size", &mut sky.sun_size),
            ("sun_power", &mut sky.sun_power),
        ] {
            if let Some(v) = number(args, key)? {
                *field = v;
            }
        }
        if let Some(color) = args.get("sun_color") {
            sky.sun_color = serde_json::from_value(color.clone())
                .map_err(|_| format!("sun_color {color} : [r, v, b] attendu, de 0 à 1"))?;
        }
        if let Some(moons) = args.get("moons") {
            let list = (moons.as_array())
                .filter(|m| m.len() <= 2)
                .ok_or("moons : liste de deux lunes au plus attendue, [] pour les retirer")?;
            let mut each = list.iter().map(moon_of);
            sky.moons = [each.next().transpose()?, each.next().transpose()?];
        }
        sky.validate()?;
        let heavens = (!earth || sky != Heavens::default()).then_some(sky);
        self.edit_environment(client, "set_heavens", |env| env.heavens = heavens)?;
        let env = Environment { heavens, ..env };
        let moons: Vec<Value> = (sky.moons.iter().flatten())
            .map(|m| invented(&env, m))
            .collect();
        let summary = if earth {
            "ciel de la Terre".to_owned()
        } else {
            format!(
                "ciel réglé : {} lune(s) inventée(s), soleil de {}°, lumière des villes {:.0} %",
                moons.len(),
                sky.sun_size,
                100.0 * sky.town
            )
        };
        let value = json!({ "heavens": sky, "moons": moons });
        Ok((vec![json_text(&value)], summary))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_heavens(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "place_sky" => self.place_sky(client, args),
            "visible_sky" => self.visible_sky(args),
            "set_heavens" => self.set_heavens(client, args),
            _ => return None,
        })
    }
}
