//! Demandes d'usure en JSON, les mêmes pour le MCP et pour Luau.

use glam::DVec3;
use se_command::{Command, EntityId};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{Environment, SerializedComponents, Tarnish, Transform3d, WearPlace, WearSettings};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::age::Shelter;
use crate::authoring::{self, Act, Measure, Path, Plan, Side, TRIAL_YEARS};
use crate::clean::{Dirt, Method};
use crate::object;
use crate::phrase::{self, Story};
use crate::scratch::Tool;
use crate::state;

/// Les gestes, sans leur préfixe.
pub const ACTS: [&str; 4] = ["age", "scratch", "clean", "dirty"];

/// Objets visés : `id`, `ids`, et tout ce dont le centre est à moins de `radius` mètres d'eux,
/// sauf ce qui est bien plus grand (le sol).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Targets {
    id: Option<u64>,
    ids: Vec<u64>,
    radius: Option<f64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Age {
    text: Option<String>,
    years: Option<f64>,
    place: Option<WearPlace>,
    shelter: Option<Shelter>,
    scratches: Option<usize>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Scratching {
    tool: Tool,
    hardness_mpa: Option<f64>,
    force: Option<f64>,
    side: Side,
    height: Option<f32>,
    length: Option<f32>,
    from: Option<[f64; 3]>,
    to: Option<[f64; 3]>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Cleaning {
    method: Method,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Dirtying {
    with: Dirt,
    amount: Option<f32>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Setting {
    on: Option<bool>,
    speed: Option<f32>,
    place: Option<WearPlace>,
    effects: Option<bool>,
}

fn read<T: DeserializeOwned>(args: Value) -> Result<T, String> {
    serde_json::from_value(args).map_err(|e| e.to_string())
}

fn within(name: &str, value: f64, low: f64, high: f64) -> Result<f64, String> {
    if (low..=high).contains(&value) {
        Ok(value)
    } else {
        Err(format!(
            "« {name} » = {value} hors limites ({low} à {high})"
        ))
    }
}

/// Sépare les objets visés du reste de la demande.
fn split(args: Value) -> Result<(Targets, Value), String> {
    let Value::Object(mut rest) = args else {
        return Err("arguments attendus : un objet JSON avec au moins `id`".to_owned());
    };
    let mut targets = serde_json::Map::new();
    for key in ["id", "ids", "radius"] {
        if let Some(value) = rest.remove(key) {
            targets.insert(key.to_owned(), value);
        }
    }
    Ok((read(Value::Object(targets))?, Value::Object(rest)))
}

fn entities(world: &mut World, targets: &Targets) -> Result<Vec<Entity>, String> {
    let asked: Vec<u64> = targets.id.iter().chain(&targets.ids).copied().collect();
    if asked.is_empty() {
        return Err("argument « id » (ou « ids ») manquant : l'objet à user".to_owned());
    }
    let mut found = Vec::with_capacity(asked.len());
    for id in asked {
        found.push(se_command::entity_by_id(world, EntityId(id)).map_err(|e| e.to_string())?);
    }
    let Some(radius) = targets.radius else {
        return Ok(found);
    };
    let radius = within("radius", radius, 0.0, 1000.0)?;
    let centers: Vec<DVec3> = found
        .iter()
        .filter_map(|e| Some(world.get::<Transform3d>(*e)?.position()))
        .collect();
    let mut query = world.query::<(Entity, &Transform3d, &EntityId)>();
    let mut near: Vec<(EntityId, Entity)> = query
        .iter(world)
        .filter(|(e, t, _)| {
            // Le sol ou une montagne passent par là sans faire partie du groupe.
            let wide = object::bounds(world, *e).is_some_and(|(a, b)| {
                f64::from(((b - a) * t.scale).length()) > 4.0 * radius.max(1.0)
            });
            !wide
                && !found.contains(e)
                && centers.iter().any(|c| c.distance(t.position()) <= radius)
        })
        .map(|(e, _, id)| (*id, e))
        .collect();
    near.sort_unstable_by_key(|(id, _)| id.0);
    found.extend(near.into_iter().map(|(_, e)| e));
    Ok(found)
}

/// Lit le geste `name` (voir [`ACTS`]).
fn act(name: &str, args: Value) -> Result<Act, String> {
    Ok(match name {
        "age" => {
            let a: Age = read(args)?;
            let mut story = a.text.as_deref().map(phrase::read).unwrap_or_default();
            if let Some(years) = a.years {
                story.years = Some(within("years", years, 0.0, 1000.0)?);
            }
            if let Some(n) = a.scratches {
                story.scratches = n.min(se_ecs::MAX_SCRATCHES);
            }
            story.place = a.place.or(story.place);
            story.shelter = a.shelter.or(story.shelter);
            if story.is_empty() {
                return Err(match a.text {
                    Some(text) => format!(
                        "« {text} » ne dit pas d'usure : donner un âge ou un état, par exemple \
                         « abandonnée depuis vingt ans au bord de la mer », « couverte de boue », \
                         ou `years`"
                    ),
                    None => "dire l'âge : `years` ou `text` (« abandonnée depuis vingt ans au \
                             bord de la mer »)"
                        .to_owned(),
                });
            }
            Act::Age(story)
        }
        "scratch" => {
            let a: Scratching = read(args)?;
            let force = within("force", a.force.unwrap_or(20.0), 0.1, 1000.0)?;
            let tool = match a.hardness_mpa {
                Some(h) => within("hardness_mpa", h, 1.0, 100_000.0)?,
                None => a.tool.hardness(),
            };
            let path = match (a.from, a.to) {
                (Some(from), Some(to)) => Path::World(from.into(), to.into()),
                (None, None) => Path::Side {
                    side: a.side,
                    height: a.height.unwrap_or(0.5),
                    length: within("length", f64::from(a.length.unwrap_or(0.6)), 0.01, 50.0)?
                        as f32,
                },
                _ => return Err("donner `from` et `to` ensemble, ou seulement `side`".to_owned()),
            };
            Act::Scratch(tool, force, path)
        }
        "clean" => Act::Clean(read::<Cleaning>(args)?.method),
        "dirty" => {
            let a: Dirtying = read(args)?;
            let usual = match a.with {
                Dirt::Mud => 400.0,
                Dirt::Dust => 15.0,
            };
            let amount = within("amount", f64::from(a.amount.unwrap_or(usual)), 0.0, 5000.0)?;
            Act::Dirty(a.with, amount as f32)
        }
        _ => {
            return Err(format!(
                "geste « {name} » inconnu ; gestes : {}",
                ACTS.join(", ")
            ));
        }
    })
}

/// Prépare le geste `name` demandé par `args`.
///
/// # Errors
/// Objet introuvable, valeur hors limites, ou phrase qui ne parle pas d'usure.
pub fn plan(
    world: &mut World,
    name: &str,
    args: Value,
    measure: Measure<'_>,
) -> Result<Plan, String> {
    let (targets, rest) = split(args)?;
    let tall = rest.get("height").is_some();
    let targets = entities(world, &targets)?;
    let mut act = act(name, rest)?;
    // À mi-hauteur d'une voiture passe le bas des vitres : sans précision, on raye la portière.
    if let Act::Scratch(_, _, Path::Side { height, .. }) = &mut act
        && !tall
        && targets
            .iter()
            .any(|e| world.get::<se_vehicle::Vehicle>(*e).is_some())
    {
        *height = 0.36;
    }
    let library = se_command::MatterLibrary::of(world).map_err(|e| e.to_string())?;
    authoring::plan(world, &library, &targets, &act, measure)
}

/// Ce que [`plan`] a changé, tel que le MCP et Luau le rendent.
#[must_use]
pub fn outcome(plan: &Plan) -> Value {
    json!({ "objects": plan.changes })
}

/// Usure d'un objet et de ce qui lui est attaché ; sans `id`, de tous les objets usés.
///
/// # Errors
/// Objet introuvable.
pub fn describe(world: &mut World, id: Option<EntityId>) -> Result<Value, String> {
    let list: Vec<(EntityId, Entity)> = match id {
        Some(id) => {
            let entity = se_command::entity_by_id(world, id).map_err(|e| e.to_string())?;
            object::group(world, entity)
        }
        None => {
            let mut query = world.query::<(&EntityId, Entity, &se_ecs::Wear)>();
            let mut all: Vec<_> = query.iter(world).map(|(id, e, _)| (*id, e)).collect();
            all.sort_unstable_by_key(|(id, _)| id.0);
            all
        }
    };
    let settings = object::settings(world);
    let physics = world.get_resource::<se_physics::Physics3d>();
    let objects: Vec<Value> = list
        .into_iter()
        .filter_map(|(id, entity)| {
            let wear = world.get::<se_ecs::Wear>(entity)?;
            let site = object::site_of(world, physics, &settings, entity, wear);
            let at = world
                .get::<Transform3d>(entity)
                .copied()
                .unwrap_or_default();
            Some(json!({
                "id": id,
                "name": world.get::<se_ecs::Name>(entity).map(|n| n.0.clone()),
                "tarnish": wear.tarnish,
                "paint_um": wear.coat,
                "place": object::place_at(world, &settings, at.position()),
                "shelter": site.shelter,
                "wear": state::summary(wear),
            }))
        })
        .collect();
    let running = object::first::<Environment>(world)
        .and_then(|e| crate::age::running(e.year.as_ref()))
        .is_some();
    Ok(json!({ "objects": objects, "settings": settings, "time_runs": running }))
}

/// Change les réglages de la scène ; rien à changer : `None`, avec les réglages actuels.
///
/// # Errors
/// Valeur hors limites.
pub fn settings(world: &mut World, args: Value) -> Result<(Option<Command>, WearSettings), String> {
    let asked: Setting = read(args)?;
    let old = object::settings(world);
    let mut new = old;
    if let Some(speed) = asked.speed {
        within(
            "speed",
            f64::from(speed),
            0.0,
            f64::from(WearSettings::FASTEST),
        )?;
        new.speed = speed;
    }
    new.on = asked.on.unwrap_or(new.on);
    new.place = asked.place.unwrap_or(new.place);
    new.effects = asked.effects.unwrap_or(new.effects);
    if new == old {
        return Ok((None, old));
    }
    let value = serde_json::to_value(new).map_err(|e| e.to_string())?;
    let mut query = world.query::<(&EntityId, &WearSettings)>();
    let holder = query.iter(world).next().map(|(id, _)| *id);
    let command = match holder {
        Some(id) => Command::SetComponent {
            id,
            name: "WearSettings".to_owned(),
            value,
        },
        None => {
            let mut components = SerializedComponents::new();
            components.insert("Name".to_owned(), json!("Usure"));
            components.insert("WearSettings".to_owned(), value);
            Command::CreateEntity {
                id: None,
                components,
                scene_order: None,
            }
        }
    };
    Ok((Some(command), new))
}

/// Table de vieillissement d'un métal nu dans chaque lieu, et l'écart entre temps vécu et
/// rattrapé.
///
/// # Errors
/// Matière inconnue ou qui ne ternit pas.
pub fn trial(world: &World, material: Option<&str>) -> Result<Value, String> {
    let id = material.unwrap_or("steel");
    let library = se_command::MatterLibrary::of(world).map_err(|e| e.to_string())?;
    let known = library.material(id).map_err(|e| e.to_string())?;
    let metal = crate::laws::tarnish_of(known);
    if metal == Tarnish::None {
        return Err(format!(
            "« {id} » ne se corrode pas à l'air ; essayer steel, zinc, copper ou aluminium"
        ));
    }
    Ok(json!({
        "material": id,
        "tarnish": metal,
        "years": TRIAL_YEARS,
        "places": authoring::trial(metal),
        "live_or_catch_up_gap_percent":
            100.0 * authoring::catch_up_gap(WearPlace::Coast, 10.0),
        "source": "ISO 9223:2012 (première année) et ISO 9224:2012 (années suivantes)",
    }))
}

/// Usure de départ d'un véhicule pas encore posé, d'après la phrase qui le décrit (« une vieille
/// voiture rouillée ») ; `None` si elle n'en parle pas.
#[must_use]
pub fn described(
    world: &World,
    params: &se_vehicle::VehicleParams,
    at: DVec3,
    text: &str,
) -> Option<(se_ecs::Wear, Story)> {
    let story = phrase::read(text);
    if story.is_empty() {
        return None;
    }
    Some((authoring::vehicle_wear(world, params, at, &story), story))
}
