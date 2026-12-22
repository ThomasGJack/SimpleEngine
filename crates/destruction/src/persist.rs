//! Ruines gardées après un redémarrage du serveur : objets cassables et éléments porteurs qui
//! ne sont plus comme la scène les a posés, débris compris.
//!
//! La base garde un enregistrement par objet touché, jamais ceux qui sont intacts. Au départ, la
//! scène est chargée d'abord, puis ses ruines la corrigent.

use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::change_detection::Tick;
use bevy_ecs::entity::Entity;
use bevy_ecs::prelude::Resource;
use bevy_ecs::query::{Or, With};
use bevy_ecs::world::World;
use se_command::{Command, EntityId, assign_ids, entity_by_id};
use se_ecs::{ComponentRegistry, Name, RealMaterial, Transform3d};
use se_physics::Collider3d;
use serde_json::{Map, Value, json};

use crate::components::{Breakable, Rubble, RubbleShards, StructurePart, StructureWear};
use crate::step::{Fallen, modified};

/// Nature des enregistrements en base.
pub const KIND: &str = "ruin";
/// Les numéros des ruines ne croisent pas ceux des constructions, donnés à partir de 1.
const SPACE: u64 = 1 << 62;

/// Objet touché depuis le dernier appel.
#[derive(Debug, Clone, PartialEq)]
pub struct RuinRecord {
    /// Numéro en base.
    pub uid: u64,
    /// Ce qu'il faut garder ; `None` : l'enregistrement n'a plus lieu d'être.
    pub data: Option<Value>,
}

/// Suivi des objets cassables d'une scène.
#[derive(Resource, Debug)]
pub struct SavedRuins {
    scene: String,
    /// Objets de la scène au chargement, cassables ou non, et leur nom.
    placed: BTreeMap<EntityId, Option<String>>,
    /// Ceux qui étaient cassables.
    whole: BTreeSet<EntityId>,
    /// Objets déjà en base.
    written: BTreeSet<EntityId>,
    /// Une autre scène a remplacé celle-ci : plus rien à garder.
    left: bool,
    last: Tick,
}

/// Ce que [`start`] a remis.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RuinReport {
    /// Objets remis dans l'état où ils étaient.
    pub loaded: usize,
    /// Enregistrements ignorés, avec la raison.
    pub errors: Vec<String>,
}

type Kept = Or<(With<Breakable>, With<Rubble>, With<StructurePart>)>;

fn uid_of(scene: &str, id: EntityId) -> Option<u64> {
    // FNV-1a sur 30 bits : deux scènes d'une même base ne se mélangent pas.
    let hash = scene.bytes().fold(0x811c_9dc5_u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    let id = u32::try_from(id.0).ok()?;
    Some(SPACE | u64::from(hash >> 2) << 32 | u64::from(id))
}

fn tracked(world: &mut World, registry: &ComponentRegistry) -> BTreeMap<EntityId, Entity> {
    let mut query = world.query_filtered::<(&EntityId, Entity), Kept>();
    // Une construction des joueurs a déjà son enregistrement.
    let ours = |e: &Entity| !registry.has(world, *e, "WorldObject");
    query
        .iter(world)
        .map(|(id, e)| (*id, e))
        .filter(|(_, e)| ours(e))
        .collect()
}

/// Commence le suivi de `scene`, déjà chargée, et y remet les ruines de la base.
pub fn start(
    world: &mut World,
    registry: &ComponentRegistry,
    scene: &str,
    records: Vec<(u64, Value)>,
) -> RuinReport {
    assign_ids(world, registry);
    let mut all = world.query::<(&EntityId, Option<&Name>)>();
    let placed: BTreeMap<EntityId, Option<String>> = all
        .iter(world)
        .map(|(id, name)| (*id, name.map(|n| n.0.clone())))
        .collect();
    let whole = tracked(world, registry).into_keys().collect();
    let mut report = RuinReport::default();
    let mut written = BTreeSet::new();
    for (uid, data) in records {
        if data["scene"] != json!(scene) {
            continue;
        }
        match restore(world, registry, &placed, &data) {
            Ok(id) => {
                report.loaded += 1;
                written.insert(id);
            }
            Err(e) => report.errors.push(format!("ruine {uid} : {e}")),
        }
    }
    let last = world.change_tick();
    world.insert_resource(SavedRuins {
        scene: scene.to_owned(),
        placed,
        whole,
        written,
        left: false,
        last,
    });
    world.increment_change_tick();
    report
}

fn restore(
    world: &mut World,
    registry: &ComponentRegistry,
    placed: &BTreeMap<EntityId, Option<String>>,
    data: &Value,
) -> Result<EntityId, String> {
    let id: EntityId =
        serde_json::from_value(data["id"].clone()).map_err(|e| format!("« id » : {e}"))?;
    let found = entity_by_id(world, id).ok();
    if placed
        .get(&id)
        .is_some_and(|name| json!(name) != data["name"])
    {
        return Err(format!(
            "la scène a changé, l'entité {id} n'est plus « {} »",
            data["name"].as_str().unwrap_or("sans nom")
        ));
    }
    let Some(components) = data["components"].as_object() else {
        // Retiré du jeu : la scène ne doit pas le faire revenir.
        if found.is_some() {
            let gone = Command::DeleteEntity { id };
            gone.apply_forward(world, registry)
                .map_err(|e| e.to_string())?;
        }
        return Ok(id);
    };
    let mut components = components.clone();
    if let Some(shards) = components.get_mut("RubbleShards") {
        lay_down(shards)?;
    }
    let mut commands = Vec::new();
    if let Some(entity) = found {
        let now = registry
            .serialize_entity(world, entity)
            .map_err(|e| e.to_string())?;
        for name in now.keys().filter(|n| !components.contains_key(*n)) {
            commands.push(Command::RemoveComponent {
                id,
                name: name.clone(),
            });
        }
        for (name, value) in &components {
            if now.get(name) != Some(value) {
                commands.push(Command::SetComponent {
                    id,
                    name: name.clone(),
                    value: value.clone(),
                });
            }
        }
    } else {
        commands.push(Command::CreateEntity {
            id: Some(id),
            components: components.into_iter().collect(),
            scene_order: None,
        });
    }
    let batch = Command::Batch {
        label: format!("ruine {id}"),
        commands,
    };
    batch
        .apply_forward(world, registry)
        .map_err(|e| e.to_string())?;
    Ok(id)
}

/// Vitesses (m/s, rad/s) sous lesquelles un morceau d'un tas est repris posé : les contacts d'un
/// gros tas ne sont pas enregistrés, et il s'affaisserait à chaque redémarrage. Un morceau que
/// rien ne porte tombe quand même.
const SLOW: (f32, f32) = (0.5, 1.0);

/// Pose les morceaux presque immobiles d'un « RubbleShards » enregistré.
///
/// # Errors
/// Composant illisible.
pub fn lay_down(shards: &mut Value) -> Result<(), String> {
    let mut read: RubbleShards =
        serde_json::from_value(shards.clone()).map_err(|e| format!("« RubbleShards » : {e}"))?;
    for s in &mut read.loose {
        if s.velocity.length() < SLOW.0 && s.spin.length() < SLOW.1 {
            (s.velocity, s.spin, s.resting) = (Default::default(), Default::default(), true);
        }
    }
    *shards = serde_json::to_value(read).map_err(|e| e.to_string())?;
    Ok(())
}

/// Objets cassés, tombés, réparés, créés ou retirés depuis le dernier appel.
pub fn take_changes(world: &mut World, registry: &ComponentRegistry) -> Vec<RuinRecord> {
    let Some(mut saved) = world.remove_resource::<SavedRuins>() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if !saved.left {
        let mut all = world.query::<&EntityId>();
        let known = all.iter(world).filter(|id| saved.placed.contains_key(id));
        saved.left = saved.placed.len() > 1 && known.count() == 0;
    }
    if !saved.left {
        collect(world, registry, &mut saved, &mut out);
    }
    saved.last = world.change_tick();
    world.increment_change_tick();
    world.insert_resource(saved);
    out
}

fn collect(
    world: &mut World,
    registry: &ComponentRegistry,
    saved: &mut SavedRuins,
    out: &mut Vec<RuinRecord>,
) {
    let now = world.change_tick();
    let here = tracked(world, registry);
    let removed: Vec<EntityId> = saved
        .whole
        .iter()
        .chain(&saved.written)
        .filter(|id| !here.contains_key(id))
        .copied()
        .collect();
    for id in removed {
        saved.whole.remove(&id);
        // Encore là, mais plus cassable : son état d'aujourd'hui, une dernière fois.
        let entity = entity_by_id(world, id).ok();
        saved.written.remove(&id);
        let data = match entity {
            Some(e) => record(world, registry, saved, id, Some(e)),
            None if saved.placed.contains_key(&id) => record(world, registry, saved, id, None),
            None => None,
        };
        if let Some(uid) = uid_of(&saved.scene, id) {
            out.push(RuinRecord { uid, data });
        }
    }
    for (id, entity) in here {
        let hurt = world.get::<Rubble>(entity).is_some()
            || world.get::<Fallen>(entity).is_some()
            || world.get::<StructureWear>(entity).is_some();
        let known = saved.written.contains(&id);
        if !hurt && !known && saved.placed.contains_key(&id) {
            continue;
        }
        let stamps = [
            modified::<Rubble>(world, entity),
            modified::<RubbleShards>(world, entity),
            modified::<StructureWear>(world, entity),
            modified::<StructurePart>(world, entity),
            modified::<Fallen>(world, entity),
            modified::<Breakable>(world, entity),
            modified::<Transform3d>(world, entity),
            modified::<Collider3d>(world, entity),
            modified::<RealMaterial>(world, entity),
        ];
        if known && !stamps.iter().any(|s| s.is_newer_than(saved.last, now)) {
            continue;
        }
        let data = record(world, registry, saved, id, Some(entity));
        if let (Some(uid), Some(_)) = (uid_of(&saved.scene, id), &data) {
            saved.written.insert(id);
            out.push(RuinRecord { uid, data });
        }
    }
}

fn record(
    world: &World,
    registry: &ComponentRegistry,
    saved: &SavedRuins,
    id: EntityId,
    entity: Option<Entity>,
) -> Option<Value> {
    let name = saved.placed.get(&id).cloned().flatten();
    let mut data = json!({ "scene": saved.scene, "id": id, "name": name });
    if let Some(entity) = entity {
        let components: Map<String, Value> = registry
            .serialize_entity(world, entity)
            .ok()?
            .into_iter()
            .collect();
        data["components"] = Value::Object(components);
    }
    Some(data)
}
