//! Scènes `.sescene` : liste d'entités et de leurs composants, en JSON versionné.
//!
//! ```json
//! {
//!   "version": 1,
//!   "entities": [
//!     { "components": { "Name": "arbre", "Transform": { "translation": [1.0, 2.0], "rotation": 0.0, "scale": [1.0, 1.0] } } }
//!   ]
//! }
//! ```
//!
//! La sortie est déterministe (entités dans l'ordre de la scène, composants et champs triés,
//! flottants écrits au plus court sans perte) : sauvegarder, recharger puis resauvegarder
//! donne un fichier identique octet pour octet.

use std::path::Path;

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use se_ecs::{ComponentRegistry, DecodedComponent, Name, SerializedComponents};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::CoreError;

/// Version actuelle du format `.sescene`.
pub const SCENE_VERSION: u32 = 1;

/// Extension des fichiers de scène (sans le point).
pub const SCENE_EXTENSION: &str = "sescene";

/// Contenu d'un fichier `.sescene`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneFile {
    /// Version du format (voir [`SCENE_VERSION`]).
    pub version: u32,
    /// Entités, dans l'ordre de la scène (aussi l'ordre de dessin pour l'instant).
    #[serde(default)]
    pub entities: Vec<SceneEntity>,
}

/// Une entité de scène.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneEntity {
    /// Composants par nom enregistré (voir `ComponentRegistry`).
    #[serde(default)]
    pub components: SerializedComponents,
}

/// Position de l'entité dans la scène chargée. Géré par le moteur, jamais sauvegardé :
/// garantit que la sauvegarde garde l'ordre du fichier.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SceneOrder(pub u64);

/// Entités de la scène dans l'ordre de sauvegarde : celles chargées d'abord (ordre du
/// fichier), puis celles créées ensuite (ordre de création).
///
/// Une entité fait partie de la scène si elle porte au moins un composant enregistré.
#[must_use]
pub fn scene_entities(world: &mut World, registry: &ComponentRegistry) -> Vec<Entity> {
    let mut query = world.query::<(Entity, Option<&SceneOrder>)>();
    let mut entities: Vec<(u64, u32, Entity)> = query
        .iter(world)
        .map(|(entity, order)| (order.map_or(u64::MAX, |o| o.0), entity.index_u32(), entity))
        .collect();
    entities.retain(|(_, _, entity)| registry.has_any(world, *entity));
    entities.sort_unstable();
    entities.into_iter().map(|(_, _, entity)| entity).collect()
}

/// Construit le contenu de scène correspondant au monde.
///
/// # Errors
/// [`CoreError::Ecs`] si un composant n'est pas sérialisable (ex. flottant NaN).
pub fn world_to_scene(
    world: &mut World,
    registry: &ComponentRegistry,
) -> Result<SceneFile, CoreError> {
    let entities = scene_entities(world, registry)
        .into_iter()
        .map(|entity| {
            Ok(SceneEntity {
                components: registry.serialize_entity(world, entity)?,
            })
        })
        .collect::<Result<_, CoreError>>()?;
    Ok(SceneFile {
        version: SCENE_VERSION,
        entities,
    })
}

/// Texte JSON (indenté, terminé par un saut de ligne) de la scène du monde.
///
/// # Errors
/// Voir [`world_to_scene`].
pub fn scene_to_string(
    world: &mut World,
    registry: &ComponentRegistry,
) -> Result<String, CoreError> {
    let scene = world_to_scene(world, registry)?;
    let value = serde_json::to_value(&scene).map_err(|e| CoreError::SceneFormat {
        origin: "(mémoire)".to_owned(),
        message: e.to_string(),
    })?;
    let mut text = String::new();
    write_json(&mut text, &value, 0);
    text.push('\n');
    Ok(text)
}

/// JSON indenté de 2 espaces, mais tableaux de valeurs simples sur une ligne
/// (`[1.0, 2.0]`) : fichiers plus courts et plus lisibles que `to_string_pretty`.
fn write_json(out: &mut String, value: &Value, depth: usize) {
    let indent = |out: &mut String, depth: usize| {
        for _ in 0..depth {
            out.push_str("  ");
        }
    };
    match value {
        Value::Object(map) if !map.is_empty() => {
            out.push_str("{\n");
            for (i, (key, item)) in map.iter().enumerate() {
                indent(out, depth + 1);
                out.push_str(&Value::String(key.clone()).to_string());
                out.push_str(": ");
                write_json(out, item, depth + 1);
                if i + 1 < map.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            indent(out, depth);
            out.push('}');
        }
        Value::Array(items) if items.iter().any(|v| v.is_object() || v.is_array()) => {
            out.push_str("[\n");
            for (i, item) in items.iter().enumerate() {
                indent(out, depth + 1);
                write_json(out, item, depth + 1);
                if i + 1 < items.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            indent(out, depth);
            out.push(']');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&item.to_string());
            }
            out.push(']');
        }
        // Valeurs simples, objets vides : écriture compacte standard.
        other => out.push_str(&other.to_string()),
    }
}

/// Écrit la scène du monde dans `path`.
///
/// # Errors
/// Composant non sérialisable ou écriture impossible.
pub fn save_scene(
    world: &mut World,
    registry: &ComponentRegistry,
    path: impl AsRef<Path>,
) -> Result<(), CoreError> {
    let path = path.as_ref();
    let text = scene_to_string(world, registry)?;
    // Écriture atomique : un plantage pendant l'enregistrement laisse l'ancienne scène intacte.
    crate::fs::write_atomic(path, text).map_err(|source| CoreError::Io {
        action: "d'écrire",
        path: path.to_owned(),
        source,
    })
}

/// Lit le fichier `.sescene` `path` et remplace les entités de la scène actuelle.
/// Renvoie le nombre d'entités chargées.
///
/// Le chargement est tout ou rien : en cas d'erreur, la scène actuelle reste intacte.
///
/// # Errors
/// Lecture impossible, JSON invalide, version non prise en charge ou composant invalide
/// (l'erreur donne le numéro et le nom de l'entité fautive).
pub fn load_scene(
    world: &mut World,
    registry: &ComponentRegistry,
    path: impl AsRef<Path>,
) -> Result<usize, CoreError> {
    let path = path.as_ref();
    let text = std::fs::read_to_string(path).map_err(|source| CoreError::Io {
        action: "de lire",
        path: path.to_owned(),
        source,
    })?;
    load_scene_str(world, registry, &text, &format!("« {} »", path.display()))
}

/// Comme [`load_scene`], depuis un texte JSON. `origin` sert dans les messages d'erreur.
///
/// Phase 101 : le fichier est lu en une passe (les entités restent du texte brut), puis les
/// composants sont décodés en parallèle par morceaux ([`crate::par_map`]) avant d'être posés
/// dans le monde dans l'ordre du fichier. Le résultat est identique au chargement séquentiel.
///
/// # Errors
/// Voir [`load_scene`].
pub fn load_scene_str(
    world: &mut World,
    registry: &ComponentRegistry,
    text: &str,
    origin: &str,
) -> Result<usize, CoreError> {
    let format_error = |message: String| CoreError::SceneFormat {
        origin: origin.to_owned(),
        message,
    };
    let raw: RawScene<'_> = serde_json::from_str(text).map_err(|e| format_error(e.to_string()))?;
    // Version vérifiée avant le reste : un fichier plus récent donne un message clair.
    let version = raw
        .version
        .ok_or_else(|| format_error("champ « version » manquant".to_owned()))?
        .as_u64()
        .ok_or_else(|| format_error("« version » doit être un entier positif".to_owned()))?;
    if version == 0 || version > u64::from(SCENE_VERSION) {
        return Err(CoreError::UnsupportedVersion {
            origin: origin.to_owned(),
            found: u32::try_from(version).unwrap_or(u32::MAX),
            supported: SCENE_VERSION,
        });
    }
    if let Some(field) = raw.unknown {
        return Err(format_error(format!(
            "unknown field `{field}`, expected `version` or `entities`"
        )));
    }

    // Décodage en parallèle : rien n'est encore posé dans le monde (tout ou rien gratuit).
    let decoded = crate::par_map(&raw.entities, DECODE_CHUNK, |index, entity| {
        decode_entity(registry, entity.get(), index, origin)
    });
    let mut entities = Vec::with_capacity(decoded.len());
    for entity in decoded {
        entities.push(entity?);
    }

    let previous = scene_entities(world, registry);
    let mut spawned = 0;
    for (index, components) in entities.into_iter().enumerate() {
        let mut entity = world.spawn(SceneOrder(index as u64));
        for component in components {
            component.insert_into(&mut entity);
        }
        spawned += 1;
    }
    for entity in previous {
        world.despawn(entity);
    }
    Ok(spawned)
}

/// Entités par morceau de décodage parallèle.
const DECODE_CHUNK: usize = 512;

/// Enveloppe du fichier lue en une passe : entités gardées en texte brut.
struct RawScene<'a> {
    version: Option<Value>,
    entities: Vec<&'a serde_json::value::RawValue>,
    unknown: Option<String>,
}

impl<'de> Deserialize<'de> for RawScene<'de> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visit;
        impl<'de> serde::de::Visitor<'de> for Visit {
            type Value = RawScene<'de>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("un objet de scène { \"version\", \"entities\" }")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut scene = RawScene {
                    version: None,
                    entities: Vec::new(),
                    unknown: None,
                };
                while let Some(key) = map.next_key::<std::borrow::Cow<'de, str>>()? {
                    match key.as_ref() {
                        "version" => scene.version = Some(map.next_value()?),
                        "entities" => scene.entities = map.next_value()?,
                        other => {
                            if scene.unknown.is_none() {
                                scene.unknown = Some(other.to_owned());
                            }
                            map.next_value::<serde::de::IgnoredAny>()?;
                        }
                    }
                }
                Ok(scene)
            }
        }
        deserializer.deserialize_map(Visit)
    }
}

/// Une entité du fichier : composants gardés en texte brut, décodés ensuite par le registre.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEntity<'a> {
    #[serde(default, borrow)]
    components: std::collections::BTreeMap<String, &'a serde_json::value::RawValue>,
}

fn decode_entity(
    registry: &ComponentRegistry,
    text: &str,
    index: usize,
    origin: &str,
) -> Result<Vec<DecodedComponent>, CoreError> {
    let entity: RawEntity<'_> = serde_json::from_str(text).map_err(|e| CoreError::SceneFormat {
        origin: origin.to_owned(),
        message: format!("entités[{index}] : {e}"),
    })?;
    let mut out = Vec::with_capacity(entity.components.len());
    for (component, raw) in &entity.components {
        match registry.decode(component, raw.get()) {
            Ok(decoded) => out.push(decoded),
            Err(source) => {
                let name = entity
                    .components
                    .get("Name")
                    .and_then(|v| serde_json::from_str::<Name>(v.get()).ok())
                    .map(|n| format!(" (« {n} »)"))
                    .unwrap_or_default();
                return Err(CoreError::SceneEntity {
                    origin: origin.to_owned(),
                    index,
                    name,
                    source,
                });
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use se_ecs::{Sprite, SpriteFilter, Transform};

    use super::*;

    fn sample_world(n: usize) -> (World, ComponentRegistry) {
        let registry = ComponentRegistry::with_base_components();
        let mut world = World::new();
        for i in 0..n {
            let x = (i % 40) as f32 * 0.37 - 7.3;
            let y = (i / 40) as f32 * 0.29 - 3.1;
            let mut sprite = Sprite::new("test/smiley_16.png");
            sprite.size = glam::Vec2::splat(0.3);
            sprite.color = [1.0, (i % 7) as f32 / 7.0, 0.5, 1.0];
            if i % 3 == 0 {
                sprite.filter = Some(SpriteFilter::Linear);
            }
            world.spawn((
                Name::new(format!("sprite_{i}")),
                Transform {
                    rotation: i as f32 * 0.1,
                    ..Transform::from_xy(x, y)
                },
                sprite,
            ));
        }
        (world, registry)
    }

    #[test]
    fn save_reload_save_is_identical() {
        let (mut world, registry) = sample_world(1000);
        let first = scene_to_string(&mut world, &registry).unwrap();

        let mut reloaded = World::new();
        let count = load_scene_str(&mut reloaded, &registry, &first, "test").unwrap();
        assert_eq!(count, 1000);
        let second = scene_to_string(&mut reloaded, &registry).unwrap();
        assert!(first == second, "la scène resauvegardée diffère");
        assert!(
            first.starts_with("{\n  \"version\": 1,\n"),
            "{}",
            &first[..40]
        );
        // Flottants f32 écrits au plus court, tableaux simples sur une ligne.
        assert!(
            first.contains("\"translation\": [-7.3, -3.1]"),
            "{}",
            &first[..400]
        );
    }

    #[test]
    fn reload_into_same_world_replaces_entities_and_keeps_order() {
        let (mut world, registry) = sample_world(50);
        let text = scene_to_string(&mut world, &registry).unwrap();
        // Créer puis supprimer des entités mélange les index libres.
        let extra: Vec<_> = (0..10).map(|_| world.spawn(Name::new("x")).id()).collect();
        for e in extra.into_iter().rev() {
            world.despawn(e);
        }
        load_scene_str(&mut world, &registry, &text, "test").unwrap();
        assert_eq!(scene_entities(&mut world, &registry).len(), 50);
        assert_eq!(scene_to_string(&mut world, &registry).unwrap(), text);
    }

    #[test]
    fn invalid_entity_leaves_scene_untouched() {
        let (mut world, registry) = sample_world(3);
        let before = scene_to_string(&mut world, &registry).unwrap();
        let bad = r#"{"version":1,"entities":[
            {"components":{"Name":"ok"}},
            {"components":{"Name":"cassé","Transform":{"translation":"ici"}}}
        ]}"#;
        let err = load_scene_str(&mut world, &registry, bad, "« bad.sescene »")
            .unwrap_err()
            .to_string();
        assert!(
            err.starts_with(
                "scène « bad.sescene », entité n° 1 (« cassé ») : composant « Transform » invalide"
            ),
            "{err}"
        );
        assert_eq!(scene_to_string(&mut world, &registry).unwrap(), before);
    }

    #[test]
    fn versions_are_checked() {
        let registry = ComponentRegistry::with_base_components();
        let mut world = World::new();
        let err = load_scene_str(&mut world, &registry, r#"{"version":2}"#, "« s »")
            .unwrap_err()
            .to_string();
        assert_eq!(
            err,
            "scène « s » en version 2, non prise en charge : ce moteur lit les versions 1 à 1"
        );
        let err = load_scene_str(&mut world, &registry, r#"{"entities":[]}"#, "« s »")
            .unwrap_err()
            .to_string();
        assert!(err.contains("« version » manquant"), "{err}");
    }

    #[test]
    fn unknown_component_lists_known_ones() {
        let registry = ComponentRegistry::with_base_components();
        let mut world = World::new();
        let text = r#"{"version":1,"entities":[{"components":{"Vie":10}}]}"#;
        let err = load_scene_str(&mut world, &registry, text, "« s »")
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("composant « Vie » inconnu ; composants enregistrés : ")
                && [
                    "Name",
                    "Occluder2d",
                    "Sprite",
                    "SpriteNormal",
                    "Tilemap",
                    "Transform"
                ]
                .iter()
                .all(|c| err.contains(c)),
            "{err}"
        );
    }

    #[test]
    fn resources_are_not_saved() {
        let registry = ComponentRegistry::with_base_components();
        let mut world = World::new();
        world.insert_resource(crate::Tick(3));
        world.spawn(Name::new("seul"));
        let scene = world_to_scene(&mut world, &registry).unwrap();
        assert_eq!(scene.entities.len(), 1);
    }
}
