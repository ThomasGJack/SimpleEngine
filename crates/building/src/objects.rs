//! Objets du monde ↔ données persistées : chaque objet devient `(uid, nature, composants
//! JSON)`, plus un objet « meta » (uid 0 : horloge, prochain uid). Les composants
//! d'affichage (`Transform3d`, `Model3d`) ne sont pas persistés : ils se recalculent.

use bevy_ecs::world::World;
use se_command::Command;
use se_destruction::structure::pieces;
use se_ecs::{ComponentRegistry, SerializedComponents};
use serde_json::{Value, json};

use crate::components::{BuildClock, COMPONENT_NAMES, Ledger, WorldObject};
use crate::index::{ObjectKind, WorldObjects, sync};

/// uid réservé à l'objet « meta » (horloge du monde, prochain uid).
pub const META_UID: u64 = 0;
/// Nature de l'objet « meta ».
pub const META_KIND: &str = "meta";

/// Un objet du monde sous forme persistable.
#[derive(Debug, Clone, PartialEq)]
pub struct ObjectData {
    /// Identifiant stable.
    pub uid: u64,
    /// Nature (`piece`, `furniture`…, ou `meta`).
    pub kind: String,
    /// Composants (`{"BuildPiece": {...}}`) ; pour `meta` : `{"clock": n, "next_uid": n}`.
    pub data: Value,
}

/// Rapport de chargement.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoadReport {
    /// Objets recréés.
    pub loaded: usize,
    /// Objets ignorés, avec la raison (uid + message).
    pub errors: Vec<String>,
}

/// Données persistables de l'objet `uid`.
#[must_use]
pub fn object_data(world: &World, registry: &ComponentRegistry, uid: u64) -> Option<ObjectData> {
    let idx = world.get_resource::<WorldObjects>()?;
    let entity = idx.entity(uid)?;
    let all = registry.serialize_entity(world, entity).ok()?;
    // Porteuse (phase 160), elle garde aussi sa matière et ce qu'il en reste.
    let bearing = all.contains_key("StructurePart");
    let kept = |k: &str| {
        k != "WorldObject" && COMPONENT_NAMES.contains(&k) || bearing && pieces::SAVED.contains(&k)
    };
    let data: serde_json::Map<String, Value> = all.into_iter().filter(|(k, _)| kept(k)).collect();
    Some(ObjectData {
        uid,
        kind: ObjectKind::of(world, entity).id().to_owned(),
        data: Value::Object(data),
    })
}

/// Objet « meta » actuel.
#[must_use]
pub fn meta_data(world: &World) -> ObjectData {
    let clock = world.get_resource::<BuildClock>().map_or(0, |c| c.tick);
    let next = world
        .get_resource::<WorldObjects>()
        .map_or(1, WorldObjects::next_uid);
    ObjectData {
        uid: META_UID,
        kind: META_KIND.to_owned(),
        data: json!({ "clock": clock, "next_uid": next }),
    }
}

/// Photographie complète du monde modifiable (meta + objets triés par uid). Deux mondes
/// identiques donnent la même photographie (test de redémarrage).
pub fn snapshot(world: &mut World, registry: &ComponentRegistry) -> Vec<ObjectData> {
    sync(world);
    let uids = world
        .get_resource::<WorldObjects>()
        .map(WorldObjects::uids)
        .unwrap_or_default();
    let mut out = vec![meta_data(world)];
    out.extend(
        uids.into_iter()
            .filter_map(|u| object_data(world, registry, u)),
    );
    out
}

/// Objets modifiés et supprimés depuis le dernier appel (sauvegarde par lots). L'objet
/// « meta » est inclus quand l'horloge a avancé.
pub fn take_changes(
    world: &mut World,
    registry: &ComponentRegistry,
) -> (Vec<ObjectData>, Vec<u64>) {
    sync(world);
    let (dirty, removed) = match world.get_resource_mut::<WorldObjects>() {
        Some(mut idx) => (
            std::mem::take(&mut idx.dirty),
            std::mem::take(&mut idx.removed),
        ),
        None => return (Vec::new(), Vec::new()),
    };
    let mut upserts: Vec<ObjectData> = dirty
        .into_iter()
        .filter_map(|u| object_data(world, registry, u))
        .collect();
    let meta = meta_data(world);
    let last = world.get_resource::<SavedMeta>().map(|m| m.0.clone());
    if last.as_ref() != Some(&meta.data) {
        world.insert_resource(SavedMeta(meta.data.clone()));
        upserts.push(meta);
    }
    (upserts, removed.into_iter().collect())
}

/// Dernière « meta » rendue par [`take_changes`].
#[derive(bevy_ecs::resource::Resource, Debug, Clone, PartialEq)]
struct SavedMeta(Value);

/// Oublie les changements en attente (après un chargement : tout est déjà en base).
pub fn mark_clean(world: &mut World) {
    sync(world);
    if let Some(mut idx) = world.get_resource_mut::<WorldObjects>() {
        idx.dirty.clear();
        idx.removed.clear();
    }
    let meta = meta_data(world).data;
    world.insert_resource(SavedMeta(meta));
}

/// Recrée les objets persistés (démarrage du serveur), via des [`Command`] : chaque objet
/// garde son uid, l'horloge et le prochain uid sont restaurés. Les objets invalides sont
/// ignorés et listés dans le rapport.
pub fn load_objects(
    world: &mut World,
    registry: &ComponentRegistry,
    objects: Vec<ObjectData>,
) -> LoadReport {
    let mut report = LoadReport::default();
    sync(world);
    let has_ledger = objects.iter().any(|o| o.kind == ObjectKind::Ledger.id());
    if has_ledger {
        // Le registre de la base remplace celui créé au démarrage.
        let mut query =
            world.query_filtered::<bevy_ecs::entity::Entity, bevy_ecs::query::With<Ledger>>();
        let existing: Vec<_> = query.iter(world).collect();
        for e in existing {
            world.despawn(e);
        }
    }
    let mut max_uid = 0;
    for object in objects {
        if object.uid == META_UID {
            if let Some(tick) = object.data.get("clock").and_then(Value::as_u64) {
                world.insert_resource(BuildClock { tick });
            }
            if let Some(next) = object.data.get("next_uid").and_then(Value::as_u64)
                && let Some(mut idx) = world.get_resource_mut::<WorldObjects>()
            {
                idx.skip_uids(next.saturating_sub(1));
            }
            continue;
        }
        let Value::Object(mut map) = object.data else {
            report.errors.push(format!(
                "objet {} : données qui ne sont pas un objet JSON",
                object.uid
            ));
            continue;
        };
        if let Some(shards) = map.get_mut("RubbleShards")
            && let Err(e) = se_destruction::persist::lay_down(shards)
        {
            report.errors.push(format!("objet {} : {e}", object.uid));
            continue;
        }
        let mut components: SerializedComponents = map.into_iter().collect();
        components.insert(
            "WorldObject".to_owned(),
            serde_json::to_value(WorldObject { uid: object.uid }).unwrap_or(Value::Null),
        );
        let command = Command::CreateEntity {
            id: None,
            components,
            scene_order: None,
        };
        match command.apply(world, registry) {
            Ok(_) => {
                report.loaded += 1;
                max_uid = max_uid.max(object.uid);
            }
            Err(e) => report.errors.push(format!("objet {} : {e}", object.uid)),
        }
    }
    sync(world);
    if let Some(mut idx) = world.get_resource_mut::<WorldObjects>() {
        idx.skip_uids(max_uid);
    }
    mark_clean(world);
    report
}
