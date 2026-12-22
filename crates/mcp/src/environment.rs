//! Phase 22 : outils MCP de l'environnement (heure, météo, saison, vent).
//!
//! Une seule entité porte le composant `Environment`. Chaque outil fait une action simple et
//! passe par `Command::SetComponent` (annulable, noté au journal IA). Si aucune entité
//! n'a d'environnement, le premier outil d'écriture en crée une (« environnement »).
//! Sur un serveur, le changement part chez tous les clients au tick suivant.

use se_command::{Command, EntityId, assign_ids, id_of};
use se_ecs::{Environment, LivingSky, Season, Weather};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, json_text};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef};

/// Noms des outils de ce module (groupe « environnement » du catalogue).
pub(crate) const TOOLS: &[&str] = &[
    "get_environment",
    "set_weather",
    "set_time_of_day",
    "set_season",
    "set_wind",
];

pub(crate) fn defs() -> Vec<ToolDef> {
    let weathers = Weather::ALL.map(Weather::name);
    let seasons = Season::ALL.map(Season::name);
    vec![
        ToolDef {
            name: "get_environment",
            description: "Lit l'environnement : heure (0-24), durée d'une journée, météo, saison, vent, neige accumulée, hauteur du soleil. Renvoie aussi les météos et saisons possibles.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
        },
        ToolDef {
            name: "set_weather",
            description: "Change la météo (nuages, pluie, orage, brouillard, neige). Sur un serveur, tous les clients la reçoivent. Annulable.",
            schema: object(
                json!({ "weather": { "type": "string", "enum": weathers } }),
                &["weather"],
            ),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "set_time_of_day",
            description: "Règle l'heure (0 à 24, ex. 6.5 = 6 h 30). `day_length` optionnel : durée d'une journée en secondes réelles (0 = heure figée). Annulable.",
            schema: object(
                json!({
                    "hour": { "type": "number", "minimum": 0, "maximum": 24 },
                    "day_length": { "type": "number", "minimum": 0 }
                }),
                &["hour"],
            ),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "set_season",
            description: "Change la saison : teinte du feuillage et de l'herbe, hauteur du soleil. Annulable.",
            schema: object(
                json!({ "season": { "type": "string", "enum": seasons } }),
                &["season"],
            ),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "set_wind",
            description: "Règle le vent en m/s (`x`, `z`) : balancement des arbres et de l'herbe, nuages, pluie. Annulable.",
            schema: object(
                json!({ "x": { "type": "number" }, "z": { "type": "number" } }),
                &["x", "z"],
            ),
            permission: Permission::Scenes,
        },
    ]
}

pub(crate) fn number(args: &Map<String, Value>, key: &str) -> Result<Option<f32>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|n| n.is_finite())
            .map(|n| Some(n as f32))
            .ok_or_else(|| format!("argument « {key} » : nombre attendu, reçu {v}")),
    }
}

fn describe(env: &Environment) -> Value {
    json!({
        "time_of_day": env.time_of_day,
        "day_length": env.day_length,
        "weather": env.weather.name(),
        "season": env.season.name(),
        "wind": env.wind,
        "snow": env.snow,
        "sun_height": env.sun_height(),
        "weathers": Weather::ALL.map(Weather::name),
        "seasons": Season::ALL.map(Season::name),
    })
}

impl ToolContext<'_> {
    /// Entité qui porte l'environnement (et sa valeur), s'il y en a une.
    pub(crate) fn environment(&mut self) -> Option<(EntityId, Environment)> {
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let world = &mut self.engine.world;
        let mut query = world.query::<(bevy_ecs::entity::Entity, &Environment)>();
        let (entity, env) = query.iter(world).next().map(|(e, env)| (e, *env))?;
        id_of(world, entity).map(|id| (id, env))
    }

    /// Applique `change` à l'environnement (créé s'il manque) via une commande annulable.
    fn edit_environment(
        &mut self,
        client: &str,
        tool: &str,
        change: impl FnOnce(&mut Environment),
    ) -> Out {
        let (out, env) = match self.environment() {
            Some((id, mut env)) => {
                change(&mut env);
                let value = serde_json::to_value(env).map_err(|e| e.to_string())?;
                let out = self.execute(
                    client,
                    tool,
                    Command::SetComponent {
                        id,
                        name: "Environment".into(),
                        value,
                    },
                )?;
                (out, env)
            }
            None => {
                let mut env = Environment::default();
                change(&mut env);
                let value = serde_json::to_value(env).map_err(|e| e.to_string())?;
                let components = [
                    ("Name".to_owned(), json!("environnement")),
                    ("Environment".to_owned(), value),
                    // Une scène neuve reçoit un ciel vivant (phase 159) ; les anciennes gardent
                    // le leur jusqu'à `set_sky` ou `add_weather`.
                    (
                        "LivingSky".to_owned(),
                        serde_json::to_value(LivingSky::default()).map_err(|e| e.to_string())?,
                    ),
                ]
                .into_iter()
                .collect();
                let out = self.execute(
                    client,
                    tool,
                    Command::CreateEntity {
                        id: None,
                        components,
                        scene_order: None,
                    },
                )?;
                (out, env)
            }
        };
        let summary = format!(
            "environnement : {} h {:02}, {}, {}, vent ({:.1}, {:.1}) m/s",
            env.time_of_day.floor(),
            ((env.time_of_day.fract()) * 60.0).round() as u32 % 60,
            env.weather.name(),
            env.season.name(),
            env.wind[0],
            env.wind[1]
        );
        let mut value = describe(&env);
        value["id"] = out["id"].clone();
        Ok((vec![json_text(&value)], summary))
    }

    fn get_environment(&mut self) -> Out {
        match self.environment() {
            Some((id, env)) => {
                let mut value = describe(&env);
                value["id"] = json!(id.0);
                let summary = format!(
                    "environnement lu (entité {id}) : {:.2} h, {}",
                    env.time_of_day,
                    env.weather.name()
                );
                Ok((vec![json_text(&value)], summary))
            }
            None => {
                let s = "aucune entité n'a de composant « Environment » (ciel par défaut). set_weather, set_time_of_day, set_season ou set_wind en créent une".to_owned();
                Ok((vec![ToolContent::Text(s.clone())], s))
            }
        }
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_environment(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "get_environment" => self.get_environment(),
            "set_weather" => match arg_str(args, "weather").and_then(Weather::parse) {
                Ok(weather) => self.edit_environment(client, tool, |e| e.weather = weather),
                Err(e) => Err(e),
            },
            "set_season" => match arg_str(args, "season").and_then(Season::parse) {
                Ok(season) => self.edit_environment(client, tool, |e| {
                    e.season = season;
                    // Avec une date (phase 162), c'est elle qui donne la saison.
                    if let Some(year) = &mut e.year {
                        year.go_to(season);
                    }
                }),
                Err(e) => Err(e),
            },
            "set_time_of_day" => {
                let parsed = number(args, "hour").and_then(|hour| {
                    let hour = hour.ok_or("argument « hour » manquant (heure de 0 à 24)")?;
                    if !(0.0..=24.0).contains(&hour) {
                        return Err(format!("heure {hour} hors de 0 à 24"));
                    }
                    let day = number(args, "day_length")?;
                    if day.is_some_and(|d| d < 0.0) {
                        return Err("« day_length » doit être ≥ 0 (0 = heure figée)".into());
                    }
                    Ok((hour, day))
                });
                match parsed {
                    Ok((hour, day)) => self.edit_environment(client, tool, |e| {
                        e.time_of_day = hour % 24.0;
                        if let Some(day) = day {
                            e.day_length = day;
                        }
                    }),
                    Err(e) => Err(e),
                }
            }
            "set_wind" => match (number(args, "x"), number(args, "z")) {
                (Ok(Some(x)), Ok(Some(z))) => {
                    self.edit_environment(client, tool, |e| e.wind = [x, z])
                }
                (Err(e), _) | (_, Err(e)) => Err(e),
                _ => Err("arguments « x » et « z » requis (vent en m/s)".into()),
            },
            _ => return None,
        })
    }
}
