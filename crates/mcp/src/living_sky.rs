//! Phase 159 : outils MCP du ciel vivant (nuages, averses, orages, fronts, éclairs).
//!
//! L'état est le composant `LivingSky`, sur l'entité de l'`Environment`. Chaque écriture passe
//! par une commande (annulable). `sky_forecast` calcule la suite du ciel sans lancer le jeu :
//! c'est la même suite que verront tous les joueurs.

use glam::DVec2;
use se_command::{Command, EntityId};
use se_ecs::{CloudCover, Environment, LivingSky, WeatherSystem, WeatherSystemKind};
use se_sky::SkyNow;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, json_text};
use crate::environment::number;
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

/// Noms des outils de ce module (groupe « environnement » du catalogue).
pub(crate) const TOOLS: &[&str] = &[
    "get_sky",
    "set_sky",
    "add_weather",
    "remove_weather",
    "sky_forecast",
];

/// Durée la plus longue d'une prévision (s) et nombre d'instants étudiés.
const LONGEST: f32 = 6.0 * 3600.0;
const MOMENTS: usize = 2000;

pub(crate) fn defs() -> Vec<ToolDef> {
    let kinds = WeatherSystemKind::ALL.map(WeatherSystemKind::name);
    let part = json!({ "type": "number", "minimum": 0, "maximum": 1 });
    vec![
        ToolDef {
            name: "get_sky",
            description: "Lit le ciel vivant : nuages, température, humidité, averses et orages en cours (position, vitesse), base et sommet des nuages. Avec `x` et `z` : le temps qu'il fait à cet endroit (couverture, pluie en mm/h, rafale) et la distance de chaque orage.",
            schema: object(
                json!({ "x": { "type": "number" }, "z": { "type": "number" } }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "set_sky",
            description: "Règle le ciel vivant (créé s'il manque). `cumulus`, `stratus`, `cirrus` : part du ciel couverte par chaque sorte de nuages (0 à 1) ; `rain` : pluie de la couche de stratus (mm/h) ; sans eux, les nuages suivent `set_weather`. `temperature` (°C) et `humidity` (0 à 1) fixent l'altitude des nuages, `instability` (0 à 1) leur hauteur. `speed` : 1 = temps réel, 60 = une heure de ciel en une minute. `follow_weather: true` : revenir à la météo générale. `living: false` : revenir au ciel simple. Annulable.",
            schema: object(
                json!({
                    "cumulus": part, "stratus": part, "cirrus": part,
                    "rain": { "type": "number", "minimum": 0, "maximum": 200 },
                    "temperature": { "type": "number", "minimum": -40, "maximum": 50 },
                    "humidity": { "type": "number", "minimum": 0.05, "maximum": 1 },
                    "instability": part,
                    "speed": { "type": "number", "minimum": 0, "maximum": 1000 },
                    "seed": { "type": "integer", "minimum": 0 },
                    "follow_weather": { "type": "boolean" },
                    "living": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "add_weather",
            description: "Fait naître une averse (`shower`), un orage (`storm`) ou un front orageux (`front`, une ligne d'orages) en `x`, `z` (m). Il se déplace avec le vent, ou vers `to_x`, `to_z` à `speed` m/s (12 par défaut). Réglages facultatifs : `radius` (m), `rain` (mm/h au cœur), `lightning` (éclairs par minute), `minutes` (durée de vie, 0 = ne finit pas), `length` (longueur d'un front, m), `grown: true` : déjà formé au lieu de grandir pendant dix minutes. Ses éclairs au sol frappent pour de vrai (feu, blessures, appareils grillés : `last_strike` de electric_state) ; `lightning: 0` pour un orage sans danger. Crée le ciel vivant s'il manque. Annulable.",
            schema: object(
                json!({
                    "kind": { "type": "string", "enum": kinds },
                    "x": { "type": "number" }, "z": { "type": "number" },
                    "to_x": { "type": "number" }, "to_z": { "type": "number" },
                    "speed": { "type": "number", "minimum": 0, "maximum": 60 },
                    "radius": { "type": "number", "minimum": 200, "maximum": 20000 },
                    "rain": { "type": "number", "minimum": 0, "maximum": 300 },
                    "lightning": { "type": "number", "minimum": 0, "maximum": 120 },
                    "minutes": { "type": "number", "minimum": 0, "maximum": 1440 },
                    "length": { "type": "number", "minimum": 0, "maximum": 200000 },
                    "grown": { "type": "boolean" }
                }),
                &["kind", "x", "z"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "remove_weather",
            description: "Retire une averse, un orage ou un front par son numéro (`id`, voir get_sky), ou tous sans `id`. Annulable.",
            schema: object(json!({ "id": { "type": "integer", "minimum": 1 } }), &[]),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "sky_forecast",
            description: "Prévoit le ciel sans lancer le jeu : pour chaque lieu de `places` ([[x, z], …]), début et fin de la pluie (s), cumul (mm), pluie la plus forte, et les prochains éclairs avec leur distance et le retard du tonnerre. `minutes` : durée étudiée (30 par défaut, 360 au plus, en temps du ciel).",
            schema: object(
                json!({
                    "places": {
                        "type": "array", "minItems": 1, "maxItems": 16,
                        "items": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 }
                    },
                    "minutes": { "type": "number", "minimum": 1, "maximum": 360 }
                }),
                &["places"],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

fn flag(args: &Map<String, Value>, key: &str) -> Result<bool, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(v) => Err(format!(
            "argument « {key} » : true ou false attendu, reçu {v}"
        )),
    }
}

fn required(args: &Map<String, Value>, key: &str) -> Result<f32, String> {
    number(args, key)?.ok_or_else(|| format!("argument « {key} » manquant (nombre)"))
}

fn whole(args: &Map<String, Value>, key: &str) -> Result<Option<u32>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| format!("argument « {key} » : entier positif attendu, reçu {v}")),
    }
}

fn system_json(sky: &LivingSky, env: &Environment, system: &WeatherSystem) -> Value {
    let v = se_sky::velocity_of(sky, system, env);
    json!({
        "id": system.id,
        "kind": system.kind.name(),
        "position": sky.position_of(system),
        "velocity": [v.x, v.y],
        "radius": system.radius,
        "rain": system.rain,
        "lightning": system.lightning,
        "age": sky.clock - system.born,
        "life": system.life,
        "presence": se_sky::presence(sky, system),
    })
}

fn describe(sky: &LivingSky, env: &Environment) -> Value {
    let now = SkyNow::new(sky, env);
    json!({
        "living": true,
        "clock": sky.clock,
        "speed": sky.speed,
        "temperature": sky.temperature,
        "humidity": sky.humidity,
        "instability": sky.instability,
        "follow_weather": sky.cover.is_none(),
        "wanted": sky.goal(env),
        "clouds": now.cover,
        "cloud_base": now.updrafts.base,
        "freezing_level": se_sky::air_of(sky).freezing_level(),
        "fair_cloud_top": now.updrafts.fair(500.0).top,
        "storm_top": now.updrafts.of(3000.0).top,
        "systems": alive(sky).map(|s| system_json(sky, env, s)).collect::<Vec<_>>(),
    })
}

/// Phénomènes en cours : ceux qui sont finis ne servent plus qu'à savoir où le sol est mouillé.
fn alive(sky: &LivingSky) -> impl Iterator<Item = &WeatherSystem> {
    sky.systems
        .iter()
        .filter(|s| s.life <= 0.0 || sky.clock - s.born < f64::from(s.life))
}

/// Ce qui arrive en un lieu pendant la prévision.
#[derive(Default)]
struct Place {
    at: [f64; 2],
    start: Option<f64>,
    end: Option<f64>,
    total: f32,
    most: f32,
}

impl ToolContext<'_> {
    /// Environnement et ciel vivant de la scène, s'il y en a.
    pub(crate) fn sky(&mut self) -> Option<(EntityId, Environment, Option<LivingSky>)> {
        let (id, env) = self.environment()?;
        let entity = se_command::entity_by_id(&mut self.engine.world, id).ok()?;
        let sky = self.engine.world.get::<LivingSky>(entity).cloned();
        Some((id, env, sky))
    }

    /// Remplace le ciel vivant par une commande annulable ; crée l'entité au besoin.
    pub(crate) fn write_sky(
        &mut self,
        client: &str,
        tool: &str,
        sky: &LivingSky,
    ) -> Result<Value, String> {
        sky.validate()?;
        let value = serde_json::to_value(sky).map_err(|e| e.to_string())?;
        let command = match self.environment() {
            Some((id, _)) => Command::SetComponent {
                id,
                name: "LivingSky".into(),
                value,
            },
            None => Command::CreateEntity {
                id: None,
                components: [
                    ("Name".to_owned(), json!("environnement")),
                    (
                        "Environment".to_owned(),
                        serde_json::to_value(Environment::default()).map_err(|e| e.to_string())?,
                    ),
                    ("LivingSky".to_owned(), value),
                ]
                .into_iter()
                .collect(),
                scene_order: None,
            },
        };
        self.execute(client, tool, command)?;
        let env = self.environment().map(|(_, env)| env).unwrap_or_default();
        Ok(describe(sky, &env))
    }

    fn get_sky(&mut self, args: &Map<String, Value>) -> Out {
        let place = match (number(args, "x")?, number(args, "z")?) {
            (Some(x), Some(z)) => Some((f64::from(x), f64::from(z))),
            (None, None) => None,
            _ => return Err("donner `x` et `z` ensemble (m), ou aucun des deux".into()),
        };
        let Some((_, env, Some(sky))) = self.sky() else {
            let s = "pas de ciel vivant dans cette scène : set_sky ou add_weather en crée un"
                .to_owned();
            return Ok((vec![ToolContent::Text(s.clone())], s));
        };
        let mut value = describe(&sky, &env);
        let mut summary = format!(
            "ciel vivant : {} averse(s) ou orage(s), nuages à {} m",
            alive(&sky).count(),
            value["cloud_base"].as_f64().unwrap_or_default().round()
        );
        if let Some((x, z)) = place {
            let here = SkyNow::new(&sky, &env).sample(x, z);
            value["here"] = json!({
                "x": x, "z": z,
                "cover": here.cover,
                "rain": here.rain,
                "snowing": here.snowing,
                "gust": [here.gust.x, here.gust.y],
                "ground_water_mm": se_sky::films(&sky, &env, &[DVec2::new(x, z)], (DVec2::new(x, z), 100.0))[0],
                "distances": alive(&sky).map(|s| {
                    let [sx, sz] = sky.position_of(s);
                    json!({ "id": s.id, "meters": (sx - x).hypot(sz - z) })
                }).collect::<Vec<_>>(),
            });
            summary += &format!(", {:.1} mm/h en ({x:.0}, {z:.0})", here.rain);
        }
        Ok((vec![json_text(&value)], summary))
    }

    fn set_sky(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let found = self.sky();
        if args.get("living") == Some(&Value::Bool(false)) {
            let Some((id, _, Some(_))) = found else {
                return Err("pas de ciel vivant à retirer dans cette scène".into());
            };
            self.execute(
                client,
                "set_sky",
                Command::RemoveComponent {
                    id,
                    name: "LivingSky".into(),
                },
            )?;
            let s = "ciel simple rétabli".to_owned();
            return Ok((vec![ToolContent::Text(s.clone())], s));
        }
        let env = found.as_ref().map(|(_, env, _)| *env).unwrap_or_default();
        let mut sky = found.and_then(|(_, _, sky)| sky).unwrap_or_default();
        if flag(args, "follow_weather")? {
            sky.cover = None;
        }
        let parts = [
            number(args, "cumulus")?,
            number(args, "stratus")?,
            number(args, "cirrus")?,
            number(args, "rain")?,
        ];
        if parts.iter().any(Option::is_some) {
            let old = sky.goal(&env);
            let [cumulus, stratus, cirrus, rain] = parts;
            let cover = CloudCover {
                cumulus: cumulus.unwrap_or(old.cumulus),
                stratus: stratus.unwrap_or(old.stratus),
                cirrus: cirrus.unwrap_or(old.cirrus),
                rain: rain.unwrap_or(old.rain),
            };
            sky.cover = Some(cover);
            // Jeu arrêté : on voit tout de suite le ciel demandé. En jeu, il change peu à peu.
            if self.run.paused {
                sky.current = Some(cover);
            }
        }
        for (key, field) in [
            ("temperature", &mut sky.temperature),
            ("humidity", &mut sky.humidity),
            ("instability", &mut sky.instability),
            ("speed", &mut sky.speed),
        ] {
            if let Some(v) = number(args, key)? {
                *field = v;
            }
        }
        if let Some(seed) = whole(args, "seed")? {
            sky.seed = seed;
        }
        let value = self.write_sky(client, "set_sky", &sky)?;
        let summary = format!(
            "ciel vivant réglé : cumulus {:.0} %, stratus {:.0} %, cirrus {:.0} %",
            100.0 * sky.goal(&env).cumulus,
            100.0 * sky.goal(&env).stratus,
            100.0 * sky.goal(&env).cirrus
        );
        Ok((vec![json_text(&value)], summary))
    }

    fn add_weather(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let name = arg_str(args, "kind")?;
        let kind = WeatherSystemKind::ALL
            .into_iter()
            .find(|k| k.name() == name)
            .ok_or_else(|| {
                let known = WeatherSystemKind::ALL.map(WeatherSystemKind::name);
                format!(
                    "phénomène « {name} » inconnu, possibles : {}",
                    known.join(", ")
                )
            })?;
        let from = [
            f64::from(required(args, "x")?),
            f64::from(required(args, "z")?),
        ];
        let mut system = WeatherSystem::of_kind(kind, from);
        for (key, field) in [
            ("radius", &mut system.radius),
            ("rain", &mut system.rain),
            ("lightning", &mut system.lightning),
            ("length", &mut system.length),
        ] {
            if let Some(v) = number(args, key)? {
                *field = v;
            }
        }
        if let Some(minutes) = number(args, "minutes")? {
            system.life = minutes * 60.0;
        }
        match (number(args, "to_x")?, number(args, "to_z")?) {
            (Some(x), Some(z)) => {
                let way = glam::Vec2::new(x - from[0] as f32, z - from[1] as f32);
                let speed = number(args, "speed")?.unwrap_or(12.0);
                system.velocity = Some((way.normalize_or_zero() * speed).to_array());
                // Il doit vivre assez longtemps pour arriver et passer.
                if args.get("minutes").is_none() && system.life > 0.0 && speed > 0.0 {
                    let crossing = (way.length() + 4.0 * system.radius) / speed;
                    system.life = system.life.max(crossing + 1800.0);
                }
            }
            (None, None) if args.get("speed").is_some() => {
                return Err("« speed » demande une direction : donner aussi `to_x` et `to_z`, ou régler le vent avec set_wind".into());
            }
            (None, None) => {}
            _ => return Err("donner `to_x` et `to_z` ensemble (m)".into()),
        }
        let mut sky = self.sky().and_then(|(_, _, sky)| sky).unwrap_or_default();
        let id = sky.add(system);
        if flag(args, "grown")?
            && let Some(s) = sky.systems.last_mut()
        {
            s.born -= 600.0;
            // Sa place demandée est celle de maintenant, pas celle d'il y a dix minutes.
            if let Some(v) = s.velocity {
                s.position[0] -= f64::from(v[0]) * 600.0;
                s.position[1] -= f64::from(v[1]) * 600.0;
            }
            if s.life > 0.0 {
                s.life += 600.0;
            }
        }
        let mut value = self.write_sky(client, "add_weather", &sky)?;
        value["id"] = json!(id);
        let summary = format!(
            "{} n° {id} né en ({:.0}, {:.0}), rayon {:.0} m, {:.0} mm/h",
            kind.name(),
            from[0],
            from[1],
            system.radius,
            system.rain
        );
        Ok((vec![json_text(&value)], summary))
    }

    fn remove_weather(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let Some((_, _, Some(mut sky))) = self.sky() else {
            return Err("pas de ciel vivant dans cette scène".into());
        };
        let before = sky.systems.len();
        match whole(args, "id")? {
            Some(id) => {
                let known: Vec<u32> = sky.systems.iter().map(|s| s.id).collect();
                sky.systems.retain(|s| s.id != id);
                if sky.systems.len() == before {
                    return Err(format!(
                        "phénomène n° {id} introuvable, numéros existants : {known:?}"
                    ));
                }
            }
            None => sky.systems.clear(),
        }
        let value = self.write_sky(client, "remove_weather", &sky)?;
        let summary = format!("{} phénomène(s) retiré(s)", before - sky.systems.len());
        Ok((vec![json_text(&value)], summary))
    }

    fn sky_forecast(&mut self, args: &Map<String, Value>) -> Out {
        let Some((_, env, Some(mut sky))) = self.sky() else {
            return Err(
                "pas de ciel vivant dans cette scène : set_sky ou add_weather en crée un".into(),
            );
        };
        let mut places: Vec<Place> = args
            .get("places")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|p| {
                let read = |i: usize| p.get(i).and_then(Value::as_f64);
                match (read(0), read(1)) {
                    (Some(x), Some(z)) => Ok(Place {
                        at: [x, z],
                        ..Place::default()
                    }),
                    _ => Err(format!("lieu {p} : deux nombres [x, z] attendus")),
                }
            })
            .collect::<Result<_, String>>()?;
        if places.is_empty() || places.len() > 16 {
            return Err("« places » : 1 à 16 lieux [[x, z], …]".into());
        }
        let span = (number(args, "minutes")?.unwrap_or(30.0) * 60.0).clamp(60.0, LONGEST);
        let step = (span / MOMENTS as f32).max(1.0);
        // Temps du ciel : la vitesse d'évolution ne change que l'attente du joueur.
        sky.speed = 1.0;
        let start = sky.clock;
        let mut strikes = Vec::new();
        while sky.clock - start < f64::from(span) {
            let before = sky.clock;
            {
                let now = SkyNow::new(&sky, &env);
                for place in &mut places {
                    let rain = now.sample(place.at[0], place.at[1]).rain;
                    place.total += rain * step / 3600.0;
                    place.most = place.most.max(rain);
                    // Une goutte de temps en temps n'est pas encore une averse.
                    if rain > 0.5 {
                        place.start.get_or_insert(before - start);
                        place.end = Some(before - start + f64::from(step));
                    }
                }
            }
            sky.advance(step, &env);
            strikes.extend(SkyNow::new(&sky, &env).strikes(before, sky.clock));
        }
        let celsius = sky.temperature;
        let result: Vec<Value> = places
            .iter()
            .map(|p| {
                let ear = glam::Vec3::new(p.at[0] as f32, 1.7, p.at[1] as f32);
                let mut near: Vec<_> = strikes
                    .iter()
                    .map(|s| (s, s.nearest_point(ear).distance(ear)))
                    .filter(|(_, d)| *d < 20_000.0)
                    .collect();
                near.truncate(8);
                json!({
                    "place": p.at,
                    "rain_starts": p.start,
                    "rain_ends": p.end,
                    "total_mm": p.total,
                    "strongest_mm_h": p.most,
                    "strikes": near.iter().map(|(s, d)| json!({
                        "at": s.at - start,
                        "position": [s.position.x, s.position.y],
                        "ground": s.ground,
                        "meters": d,
                        "thunder_delay": s.thunder_delay(ear, celsius),
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        let summary = places
            .iter()
            .map(|p| match p.start {
                Some(t) => format!("({:.0}, {:.0}) : pluie dans {:.0} s", p.at[0], p.at[1], t),
                None => format!("({:.0}, {:.0}) : pas de pluie", p.at[0], p.at[1]),
            })
            .collect::<Vec<_>>()
            .join(" ; ");
        let value = json!({
            "seconds": span,
            "places": result,
            "strike_count": strikes.len(),
        });
        Ok((vec![json_text(&value)], summary))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_living_sky(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "get_sky" => self.get_sky(args),
            "set_sky" => self.set_sky(client, args),
            "add_weather" => self.add_weather(client, args),
            "remove_weather" => self.remove_weather(client, args),
            "sky_forecast" => self.sky_forecast(args),
            _ => return None,
        })
    }
}
