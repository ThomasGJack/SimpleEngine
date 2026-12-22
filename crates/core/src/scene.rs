//! Scènes `.sescene` : liste d'entités et de leurs composants, en JSON versionné.
//!
//! ```json
//! {
//!   "version": 2,
//!   "entities": [
//!     { "components": { "Name": "arbre", "Transform": { "translation": [1.0, 2.0], "rotation": 0.0, "scale": [1.0, 1.0] } } }
//!   ]
//! }
//! ```
//!
//! Objets attachés (phase 110) : une entité qui a des enfants porte un `id`, valable dans ce
//! fichier seulement ; ses enfants le citent dans leur composant `Parent`.
//!
//! ```json
//! { "id": 1, "components": { "Name": "voiture", "Transform3d": { "translation": [0, 0, 0] } } },
//! { "components": { "Name": "roue", "Parent": { "id": 1, "local": { "translation": [0.8, 0.3, 1.2] } } } }
//! ```
//!
//! Un composant qui cite d'autres entités ([`ComponentRegistry::link_entities`], phase 163 :
//! le logement ou la famille d'un habitant) garde ses liens de la même façon : les entités
//! citées portent un `id`, et les citations emploient ces `id`.
//!
//! La sortie est déterministe (entités dans l'ordre de la scène, composants et champs triés,
//! flottants écrits au plus court sans perte) : sauvegarder, recharger puis resauvegarder
//! donne un fichier identique octet pour octet.

use std::collections::HashSet;
use std::path::Path;

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::query::With;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use se_ecs::{
    ComponentRegistry, DecodedComponent, EntityId, IdAllocator, Name, Parent, SerializedComponents,
};
pub use se_ecs::{parent_id, set_parent_id};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{CoreError, FileKind};

/// Version actuelle du format `.sescene`.
///
/// - 1 : liste d'entités et de composants ;
/// - 2 (phase 110) : champ `id` des entités qui servent de parent (composant `Parent`).
pub const SCENE_VERSION: u32 = 2;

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
    /// Identifiant de l'entité dans ce fichier, cité par le `Parent` de ses enfants ou par un
    /// composant qui la désigne. Écrit seulement pour les entités citées.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    /// Composants par nom enregistré (voir `ComponentRegistry`).
    #[serde(default)]
    pub components: SerializedComponents,
}

impl SceneFile {
    /// Lit une scène, dans n'importe quelle version connue, et la rend dans la version
    /// courante. `origin` sert dans les messages d'erreur.
    ///
    /// # Errors
    /// JSON invalide, version trop récente ou contenu inattendu.
    pub fn from_json(text: &str, origin: &str) -> Result<Self, CoreError> {
        let text = text.trim_start_matches('\u{feff}');
        let error = |e: serde_json::Error| CoreError::SceneFormat {
            origin: origin.to_owned(),
            message: e.to_string(),
        };
        let mut value: Value = serde_json::from_str(text).map_err(error)?;
        crate::upgrade(FileKind::Scene, &mut value, origin)?;
        serde_json::from_value(value).map_err(error)
    }
}

/// Nombre de fois où la scène de ce monde a été remplacée (chargement, Stop de l'éditeur). Un système qui garde en mémoire quelque chose sans
/// entité (une onde de choc en route) l'oublie quand ce nombre change.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SceneLoads(u64);

impl SceneLoads {
    /// À appeler quand toutes les entités de la scène sont remplacées d'un coup.
    pub fn bump(world: &mut World) {
        world.get_resource_or_insert_with(Self::default).0 += 1;
    }
}

/// Position de l'entité dans la scène chargée. Géré par le moteur, jamais sauvegardé :
/// garantit que la sauvegarde garde l'ordre du fichier.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SceneOrder(pub u64);

/// Entité que le moteur recalcule à partir des autres (intérieur d'un vaisseau, phase 170) :
/// jamais enregistrée dans une scène.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Derived;

/// Entités de la scène dans l'ordre de sauvegarde : celles chargées d'abord (ordre du
/// fichier), puis celles créées ensuite (ordre de création).
///
/// Une entité fait partie de la scène si elle porte au moins un composant enregistré.
#[must_use]
pub fn scene_entities(world: &mut World, registry: &ComponentRegistry) -> Vec<Entity> {
    let mut query =
        world.query_filtered::<(Entity, Option<&SceneOrder>), bevy_ecs::query::Without<Derived>>();
    let mut entities: Vec<(u64, u32, Entity)> = query
        .iter(world)
        .map(|(entity, order)| (order.map_or(u64::MAX, |o| o.0), entity.index_u32(), entity))
        .collect();
    entities.retain(|(_, _, entity)| registry.has_any(world, *entity));
    entities.sort_unstable();
    entities.into_iter().map(|(_, _, entity)| entity).collect()
}

/// Entités qui portent le composant `C`, dans l'ordre de [`scene_entities`]. Ne parcourt que
/// celles-ci : à préférer à chaque image ou à chaque tick dans un monde très peuplé.
#[must_use]
pub fn scene_entities_with<C: Component>(world: &mut World) -> Vec<Entity> {
    let mut query = world.query_filtered::<(Entity, Option<&SceneOrder>), With<C>>();
    let mut entities: Vec<(u64, u32, Entity)> = query
        .iter(world)
        .map(|(entity, order)| (order.map_or(u64::MAX, |o| o.0), entity.index_u32(), entity))
        .collect();
    entities.sort_unstable();
    entities.into_iter().map(|(_, _, entity)| entity).collect()
}

/// Sprites dans l'ordre où ils se dessinent : par plan ([`se_ecs::Sprite::layer`]), puis dans
/// l'ordre de la scène.
#[must_use]
pub fn sprites_in_order(world: &mut World) -> Vec<Entity> {
    let mut sprites = scene_entities_with::<se_ecs::Sprite>(world);
    let layer = |e: &Entity| world.get::<se_ecs::Sprite>(*e).map_or(0, |s| s.layer);
    if sprites.iter().any(|e| layer(e) != 0) {
        sprites.sort_by_key(layer);
    }
    sprites
}

/// Construit le contenu de scène correspondant au monde.
///
/// # Errors
/// [`CoreError::Ecs`] si un composant n'est pas sérialisable.
pub fn world_to_scene(
    world: &mut World,
    registry: &ComponentRegistry,
) -> Result<SceneFile, CoreError> {
    let entities = scene_entities(world, registry);
    scene_of_entities(world, registry, &entities)
}

/// Comme [`world_to_scene`], pour une partie des entités, dans l'ordre donné.
///
/// Les parents reçoivent un `id` propre au fichier (1, 2, 3… dans l'ordre). Le lien vers un
/// parent absent de `entities` n'est pas écrit : l'enfant garde sa position dans le monde.
///
/// # Errors
/// Voir [`world_to_scene`].
pub fn scene_of_entities(
    world: &World,
    registry: &ComponentRegistry,
    entities: &[Entity],
) -> Result<SceneFile, CoreError> {
    let mut cited = std::collections::HashSet::new();
    for entity in entities {
        if let Some(parent) = se_ecs::parent_of(world, *entity) {
            cited.insert(parent);
        }
    }
    let mut out = entities
        .iter()
        .map(|entity| Ok(registry.serialize_entity(world, *entity)?))
        .collect::<Result<Vec<SerializedComponents>, CoreError>>()?;
    // Entités citées par d'autres composants que `Parent`.
    let mut linked = std::collections::HashSet::new();
    for components in &mut out {
        rewrite_links(registry, components, &mut |id| {
            linked.insert(id);
            Some(id)
        });
    }
    let mut file_ids = std::collections::HashMap::new();
    let mut by_id = std::collections::HashMap::new();
    if !cited.is_empty() || !linked.is_empty() {
        for entity in entities {
            let id = world.get::<EntityId>(*entity).map(|i| i.0);
            let is_linked = id.is_some_and(|i| linked.contains(&i));
            if cited.contains(entity) || is_linked {
                let file_id = file_ids.len() as u64 + 1;
                file_ids.insert(*entity, file_id);
                if let Some(id) = id {
                    by_id.insert(id, file_id);
                }
            }
        }
    }
    let entities = entities
        .iter()
        .zip(out)
        .map(|(entity, mut components)| {
            let parent = se_ecs::parent_of(world, *entity).and_then(|p| file_ids.get(&p));
            set_parent_id(&mut components, parent.copied());
            rewrite_links(registry, &mut components, &mut |id| by_id.get(&id).copied());
            SceneEntity {
                id: file_ids.get(entity).copied(),
                components,
            }
        })
        .collect();
    Ok(SceneFile {
        version: SCENE_VERSION,
        entities,
    })
}

/// Photo de la partie en cours : comme [`world_to_scene`], mais chaque entité garde son
/// identifiant. Les scripts rangent des numéros d'entité dans leurs données ; ils doivent encore
/// désigner la même chose à la reprise. À relire avec [`restore_scene_str`].
///
/// # Errors
/// Voir [`world_to_scene`].
pub fn world_snapshot(
    world: &mut World,
    registry: &ComponentRegistry,
) -> Result<SceneFile, CoreError> {
    let entities = scene_entities(world, registry);
    scene_with_ids(world, registry, &entities)
}

/// Relit une photo de [`world_snapshot`] : les entités retrouvent leur identifiant.
///
/// # Errors
/// Voir [`load_scene`].
pub fn restore_scene_str(
    world: &mut World,
    registry: &ComponentRegistry,
    text: &str,
    origin: &str,
) -> Result<usize, CoreError> {
    load_text(world, registry, text, origin, &HashSet::new(), Some(1))
}

/// Comme [`scene_of_entities`], mais chaque entité garde son identifiant du monde, et ce qui cite
/// une entité absente de `entities` (un joueur) reste écrit. À relire avec
/// [`load_scene_with_ids`]. Les entités doivent déjà avoir un identifiant.
///
/// # Errors
/// Voir [`world_to_scene`].
pub fn scene_with_ids(
    world: &World,
    registry: &ComponentRegistry,
    entities: &[Entity],
) -> Result<SceneFile, CoreError> {
    let known: HashSet<Entity> = entities.iter().copied().collect();
    let id_of = |entity: Entity| world.get::<EntityId>(entity).map(|id| id.0);
    let entities = entities
        .iter()
        .map(|entity| {
            let mut components = registry.serialize_entity(world, *entity)?;
            let parent = se_ecs::parent_of(world, *entity).filter(|p| known.contains(p));
            set_parent_id(&mut components, parent.and_then(id_of));
            Ok(SceneEntity {
                id: id_of(*entity),
                components,
            })
        })
        .collect::<Result<_, CoreError>>()?;
    Ok(SceneFile {
        version: SCENE_VERSION,
        entities,
    })
}

/// Remplace les entités citées par les composants (hors `Parent`).
fn rewrite_links(
    registry: &ComponentRegistry,
    components: &mut SerializedComponents,
    map: &mut dyn FnMut(u64) -> Option<u64>,
) {
    for (name, value) in components.iter_mut() {
        if let Some(links) = registry.entity_links(name) {
            links(value, map);
        }
    }
}

/// Comme [`resolve_scene_ids`], et corrige aussi les entités citées par les autres composants
/// ([`ComponentRegistry::link_entities`]).
///
/// # Errors
/// Voir [`resolve_scene_ids`].
pub fn resolve_scene_links(
    entities: &mut [SceneEntity],
    registry: &ComponentRegistry,
    origin: &str,
    allocate: impl FnMut() -> u64,
) -> Result<(), CoreError> {
    let old: Vec<Option<u64>> = entities.iter().map(|e| e.id).collect();
    resolve_scene_ids(entities, origin, allocate)?;
    let ids: std::collections::HashMap<u64, u64> = old
        .iter()
        .zip(entities.iter())
        .filter_map(|(old, e)| Some(((*old)?, e.id?)))
        .collect();
    for entity in entities {
        rewrite_links(registry, &mut entity.components, &mut |id| {
            ids.get(&id).copied()
        });
    }
    Ok(())
}

/// Remplace les `id` propres au fichier par des identifiants donnés par `allocate`, dans les
/// entités et dans les liens `Parent` (avant de créer les entités dans un monde).
///
/// # Errors
/// `id` en double, parent absent du fichier ou boucle, avec le n° de l'entité fautive.
pub fn resolve_scene_ids(
    entities: &mut [SceneEntity],
    origin: &str,
    mut allocate: impl FnMut() -> u64,
) -> Result<(), CoreError> {
    let links: Vec<_> = entities
        .iter()
        .map(|e| (e.id, parent_id(&e.components)))
        .collect();
    let ids = map_scene_ids(&links, origin, &mut allocate)?;
    for entity in entities {
        entity.id = entity.id.and_then(|id| ids.get(&id).copied());
        if let Some(parent) = parent_id(&entity.components) {
            set_parent_id(&mut entity.components, ids.get(&parent).copied());
        }
    }
    Ok(())
}

/// Vérifie les liens `(id, parent)` d'un fichier et associe un nouvel ID à chaque `id`.
fn map_scene_ids(
    links: &[(Option<u64>, Option<u64>)],
    origin: &str,
    allocate: &mut impl FnMut() -> u64,
) -> Result<std::collections::HashMap<u64, u64>, CoreError> {
    let error = |index: usize, message: String| CoreError::SceneFormat {
        origin: origin.to_owned(),
        message: format!("entités[{index}] : {message}"),
    };
    let mut ids = std::collections::HashMap::new();
    let mut parents = std::collections::HashMap::new();
    for (index, (id, parent)) in links.iter().enumerate() {
        let Some(id) = id else { continue };
        if ids.insert(*id, allocate()).is_some() {
            return Err(error(index, format!("« id » {id} utilisé deux fois")));
        }
        parents.insert(*id, *parent);
    }
    // Entités dont la chaîne de parents finit bien : chaque maillon n'est remonté qu'une fois.
    let mut rooted = std::collections::HashSet::new();
    let mut chain = Vec::new();
    for (index, (id, parent)) in links.iter().enumerate() {
        let Some(parent) = parent else { continue };
        if !ids.contains_key(parent) {
            let mut known: Vec<u64> = ids.keys().copied().collect();
            known.sort_unstable();
            let known: Vec<String> = known.iter().take(50).map(ToString::to_string).collect();
            return Err(error(
                index,
                format!(
                    "parent {parent} introuvable dans le fichier ; « id » présents : {}",
                    if known.is_empty() {
                        "aucun (ajouter \"id\" à l'entité parent)".to_owned()
                    } else {
                        known.join(", ")
                    }
                ),
            ));
        }
        // Remonte la chaîne : plus de maillons que d'entités numérotées = boucle.
        let mut current = id.is_some().then_some(*parent);
        chain.clear();
        while let Some(p) = current
            && !rooted.contains(&p)
        {
            if Some(p) == *id || chain.len() > ids.len() {
                return Err(error(
                    index,
                    format!("les parents forment une boucle (parent {parent})"),
                ));
            }
            chain.push(p);
            current = parents.get(&p).copied().flatten();
        }
        rooted.extend(chain.drain(..));
    }
    Ok(ids)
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
    Ok(json_text(&value))
}

/// Texte d'un fichier du moteur : JSON indenté lisible, terminé par un saut de ligne.
pub(crate) fn json_text(value: &Value) -> String {
    let mut text = String::new();
    write_json(&mut text, value, 0);
    text.push('\n');
    text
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
    load_scene_keeping(world, registry, path, &HashSet::new())
}

/// Comme [`load_scene`], mais les entités `keep` de la scène actuelle restent dans le monde.
///
/// # Errors
/// Voir [`load_scene`].
pub fn load_scene_keeping(
    world: &mut World,
    registry: &ComponentRegistry,
    path: impl AsRef<Path>,
    keep: &HashSet<Entity>,
) -> Result<usize, CoreError> {
    let path = path.as_ref();
    let text = crate::read_text(path, "un fichier .sescene").map_err(|source| CoreError::Io {
        action: "de lire",
        path: path.to_owned(),
        source,
    })?;
    load_scene_str_keeping(
        world,
        registry,
        &text,
        &format!("« {} »", path.display()),
        keep,
    )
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
    load_scene_str_keeping(world, registry, text, origin, &HashSet::new())
}

/// Comme [`load_scene_str`], mais les entités `keep` restent dans le monde.
///
/// # Errors
/// Voir [`load_scene`].
pub fn load_scene_str_keeping(
    world: &mut World,
    registry: &ComponentRegistry,
    text: &str,
    origin: &str,
    keep: &HashSet<Entity>,
) -> Result<usize, CoreError> {
    load_text(world, registry, text, origin, keep, None)
}

/// Relit une scène écrite par [`scene_with_ids`] : les entités reprennent leur identifiant, et
/// ce qui cite une entité absente (un joueur pas encore revenu) reste tel quel. `next` est le
/// prochain identifiant que le monde d'origine aurait donné.
///
/// Si une entité de ce monde a déjà un identifiant, la scène se relit comme les autres.
///
/// # Errors
/// Voir [`load_scene`].
pub fn load_scene_with_ids(
    world: &mut World,
    registry: &ComponentRegistry,
    path: impl AsRef<Path>,
    next: u64,
) -> Result<usize, CoreError> {
    let path = path.as_ref();
    let text = crate::read_text(path, "un fichier .sescene").map_err(|source| CoreError::Io {
        action: "de lire",
        path: path.to_owned(),
        source,
    })?;
    let empty = world.query::<&EntityId>().iter(world).next().is_none();
    let origin = format!("« {} »", path.display());
    let own_ids = empty.then_some(next);
    load_text(world, registry, &text, &origin, &HashSet::new(), own_ids)
}

/// Lecture d'une scène. `own_ids` : garde les identifiants du fichier, le suivant étant celui-ci.
fn load_text(
    world: &mut World,
    registry: &ComponentRegistry,
    text: &str,
    origin: &str,
    keep: &HashSet<Entity>,
    own_ids: Option<u64>,
) -> Result<usize, CoreError> {
    let text = text.trim_start_matches('\u{feff}');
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
    // Phase 111 : un fichier plus ancien dont le contenu a changé de forme est converti.
    let from = u32::try_from(version).unwrap_or(SCENE_VERSION);
    if from < SCENE_VERSION && FileKind::Scene.rewrites_from(from) {
        let mut value: Value =
            serde_json::from_str(text).map_err(|e| format_error(e.to_string()))?;
        crate::upgrade(FileKind::Scene, &mut value, origin)?;
        return load_text(world, registry, &value.to_string(), origin, keep, own_ids);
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
    let mut links = Vec::with_capacity(decoded.len());
    for entity in decoded {
        let entity = entity?;
        links.push((entity.id, entity.parent.map(|p| p.id.0)));
        entities.push(entity);
    }
    number_by_rank(registry, &mut entities, &mut links);
    // Les parents reçoivent un vrai ID du monde, et leurs enfants le citent.
    let linked = links.iter().any(|(id, _)| id.is_some());
    let ids = if linked || links.iter().any(|(_, parent)| parent.is_some()) {
        let mut alloc = id_allocator(world);
        let ids = if let Some(next) = own_ids {
            // `map_scene_ids` demande un numéro par entité numérotée, dans l'ordre du fichier.
            let mut own = links.iter().filter_map(|(id, _)| *id);
            alloc.reserve(EntityId(next.saturating_sub(1)));
            map_scene_ids(&links, origin, &mut || {
                let id = own.next().unwrap_or(0);
                alloc.reserve(EntityId(id));
                id
            })?
        } else {
            map_scene_ids(&links, origin, &mut || alloc.allocate().0)?
        };
        world.insert_resource(alloc);
        ids
    } else {
        std::collections::HashMap::new()
    };
    for entity in &mut entities {
        for (name, mut value) in std::mem::take(&mut entity.links) {
            if let Some(links) = registry.entity_links(&name) {
                links(&mut value, &mut |id| {
                    ids.get(&id).copied().or(own_ids.map(|_| id))
                });
            }
            // Déjà lu une fois sans erreur : seuls les numéros ont changé.
            let decoded = registry
                .decode(&name, &value.to_string())
                .map_err(CoreError::Ecs)?;
            entity.components.push(decoded);
        }
    }

    SceneLoads::bump(world);
    let mut previous = scene_entities(world, registry);
    previous.retain(|entity| !keep.contains(entity));
    let mut spawned = 0;
    for (index, loaded) in entities.into_iter().enumerate() {
        let mut entity = world.spawn(SceneOrder(index as u64));
        for component in loaded.components {
            component.insert_into(&mut entity);
        }
        if let Some(id) = loaded.id.and_then(|id| ids.get(&id)) {
            entity.insert(EntityId(*id));
        }
        if let Some(mut parent) = loaded.parent
            && let Some(id) = ids.get(&parent.id.0)
        {
            parent.id = EntityId(*id);
            entity.insert(parent);
        }
        spawned += 1;
    }
    for entity in previous {
        // Un enfant a pu partir avec son parent.
        if let Ok(entity) = world.get_entity_mut(entity) {
            entity.despawn();
        }
    }
    if linked {
        se_ecs::propagate_attachments(world);
    }
    Ok(spawned)
}

/// Scène sans aucun « id » (ancienne, ou écrite à la main) dont un composant cite pourtant une
/// entité : le numéro cité est son rang dans le fichier, à partir de 1. C'est l'ID qu'elle
/// recevait dans un monde neuf.
fn number_by_rank(
    registry: &ComponentRegistry,
    entities: &mut [LoadedEntity],
    links: &mut [(Option<u64>, Option<u64>)],
) {
    if links.iter().any(|(id, _)| id.is_some()) {
        return;
    }
    let mut cited = std::collections::BTreeSet::new();
    for (name, value) in entities.iter().flat_map(|e| &e.links) {
        if let Some(read) = registry.entity_links(name) {
            read(&mut value.clone(), &mut |id| {
                cited.insert(id);
                Some(id)
            });
        }
    }
    for id in cited {
        let rank = usize::try_from(id).ok().and_then(|i| i.checked_sub(1));
        if let Some(rank) = rank.filter(|r| *r < entities.len()) {
            entities[rank].id = Some(id);
            links[rank].0 = Some(id);
        }
    }
}

/// Allocateur d'IDs du monde (créé après le plus grand ID présent s'il n'y en a pas).
fn id_allocator(world: &mut World) -> IdAllocator {
    if let Some(alloc) = world.get_resource::<IdAllocator>() {
        return *alloc;
    }
    let mut query = world.query::<&EntityId>();
    let max = query.iter(world).map(|i| i.0).max().unwrap_or(0);
    IdAllocator::starting_at(max.saturating_add(1))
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
    #[serde(default)]
    id: Option<u64>,
    #[serde(default, borrow)]
    components: std::collections::BTreeMap<String, &'a serde_json::value::RawValue>,
}

/// Entité décodée, pas encore posée dans le monde.
struct LoadedEntity {
    id: Option<u64>,
    parent: Option<Parent>,
    components: Vec<DecodedComponent>,
    /// Composants qui citent d'autres entités, posés quand les IDs sont connus.
    links: Vec<(String, Value)>,
}

fn decode_entity(
    registry: &ComponentRegistry,
    text: &str,
    index: usize,
    origin: &str,
) -> Result<LoadedEntity, CoreError> {
    let entity: RawEntity<'_> = serde_json::from_str(text).map_err(|e| CoreError::SceneFormat {
        origin: origin.to_owned(),
        message: format!("entités[{index}] : {e}"),
    })?;
    let mut out = Vec::with_capacity(entity.components.len());
    let mut parent = None;
    let mut links = Vec::new();
    for (component, raw) in &entity.components {
        // Posé après coup, quand les IDs du fichier sont devenus des IDs du monde. Un lien
        // illisible passe au registre, qui donne l'erreur.
        if component == se_ecs::PARENT
            && let Ok(link) = serde_json::from_str::<Parent>(raw.get())
        {
            parent = Some(link);
            continue;
        }
        match registry.decode(component, raw.get()) {
            Ok(_) if registry.entity_links(component).is_some() => links.push((
                component.clone(),
                serde_json::from_str(raw.get()).unwrap_or_default(),
            )),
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
    Ok(LoadedEntity {
        id: entity.id,
        parent,
        components: out,
        links,
    })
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
            first.starts_with("{\n  \"version\": 2,\n"),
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
    fn entities_with_a_component_keep_the_scene_order() {
        let (mut world, registry) = sample_world(20);
        world.spawn(Name::new("sans position"));
        let expected: Vec<Entity> = scene_entities(&mut world, &registry)
            .into_iter()
            .filter(|e| world.get::<Transform>(*e).is_some())
            .collect();
        assert_eq!(expected.len(), 20);
        assert_eq!(scene_entities_with::<Transform>(&mut world), expected);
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
        let err = load_scene_str(&mut world, &registry, r#"{"version":3}"#, "« s »")
            .unwrap_err()
            .to_string();
        assert_eq!(
            err,
            "scène « s » en version 3, non prise en charge : ce moteur lit les versions 1 à 2"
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
    fn attached_entities_survive_save_and_load() {
        let registry = ComponentRegistry::with_base_components();
        let mut world = World::new();
        let mut at = |name: &str, x: f32| {
            world
                .spawn((Name::new(name), se_ecs::Transform3d::from_xyz(x, 0.0, 0.0)))
                .id()
        };
        // Enfant créé avant son parent : l'ordre du fichier ne compte pas.
        let (wheel, car, bolt) = (at("roue", 11.0), at("voiture", 10.0), at("écrou", 11.5));
        world
            .get_mut::<se_ecs::Transform3d>(car)
            .unwrap()
            .rotation
            .y = 30.0;
        se_ecs::attach(&mut world, wheel, car, None).unwrap();
        se_ecs::attach(&mut world, bolt, wheel, None).unwrap();
        let text = scene_to_string(&mut world, &registry).unwrap();

        // Dans le même monde (IDs différents) comme dans un neuf : même fichier.
        load_scene_str(&mut world, &registry, &text, "test").unwrap();
        assert_eq!(scene_to_string(&mut world, &registry).unwrap(), text);
        let mut fresh = World::new();
        assert_eq!(
            load_scene_str(&mut fresh, &registry, &text, "test").unwrap(),
            3
        );
        assert_eq!(scene_to_string(&mut fresh, &registry).unwrap(), text);
        let entities = scene_entities(&mut fresh, &registry);
        assert_eq!(se_ecs::root_of(&fresh, entities[2]), entities[1]);
    }

    #[test]
    fn broken_links_are_explained_and_change_nothing() {
        let (mut world, registry) = sample_world(2);
        let before = scene_to_string(&mut world, &registry).unwrap();
        let mut fail = |entities: &str| {
            let text = format!("{{\"version\":2,\"entities\":[{entities}]}}");
            load_scene_str(&mut world, &registry, &text, "« s »")
                .unwrap_err()
                .to_string()
        };
        let err = fail(r#"{"id":4,"components":{}},{"components":{"Parent":{"id":9}}}"#);
        assert!(
            err.contains("entités[1]") && err.contains("parent 9") && err.contains("présents : 4"),
            "{err}"
        );
        let err = fail(r#"{"id":4,"components":{}},{"id":4,"components":{}}"#);
        assert!(err.contains("deux fois"), "{err}");
        let err = fail(
            r#"{"id":1,"components":{"Parent":{"id":2}}},{"id":2,"components":{"Parent":{"id":1}}}"#,
        );
        assert!(err.contains("boucle"), "{err}");
        let err = fail(r#"{"id":1,"components":{"Parent":{"local":{}}}}"#);
        assert!(err.contains("« Parent » invalide"), "{err}");
        assert_eq!(scene_to_string(&mut world, &registry).unwrap(), before);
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

    /// Phase 163 : un composant qui cite d'autres entités.
    #[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
    struct Friend {
        of: Option<EntityId>,
    }

    #[test]
    fn components_that_name_entities_keep_their_links() {
        let mut registry = ComponentRegistry::with_base_components();
        registry.register::<Friend>("Friend").unwrap();
        registry.link_entities("Friend", |v, map| {
            if let Some(id) = v["of"].as_u64() {
                v["of"] = map(id).map_or(Value::Null, Value::from);
            }
        });
        let mut world = World::new();
        // Numéros à trous, comme après des suppressions ; 99 n'est pas dans la scène.
        for (name, id, of) in [("a", 40, 70), ("b", 50, 99), ("c", 70, 40)] {
            world.spawn((
                Name::new(name),
                EntityId(id),
                Friend {
                    of: Some(EntityId(of)),
                },
            ));
        }
        let text = scene_to_string(&mut world, &registry).unwrap();
        let mut again = World::new();
        load_scene_str(&mut again, &registry, &text, "test").unwrap();
        let mut q = again.query::<(&Name, Option<&EntityId>, &Friend)>();
        let all: std::collections::BTreeMap<String, (Option<EntityId>, Option<EntityId>)> = q
            .iter(&again)
            .map(|(n, id, f)| (n.0.clone(), (id.copied(), f.of)))
            .collect();
        assert_eq!(all["a"].1, all["c"].0);
        assert_eq!(all["c"].1, all["a"].0);
        assert!(all["a"].0.is_some());
        assert_eq!(all["b"].1, None, "ami parti");
        assert_eq!(scene_to_string(&mut again, &registry).unwrap(), text);

        // Même résultat par la liste d'entités (outil MCP load_scene).
        let mut file = SceneFile::from_json(&text, "test").unwrap();
        let mut next = 500;
        resolve_scene_links(&mut file.entities, &registry, "test", || {
            next += 1;
            next
        })
        .unwrap();
        assert_eq!(
            file.entities[0].components["Friend"]["of"],
            file.entities[2].id.unwrap()
        );
    }
}
