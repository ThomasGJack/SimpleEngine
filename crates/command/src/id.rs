//! Identifiants d'entité dans les commandes ([`EntityId`] est défini dans `se_ecs`).

use std::collections::BTreeMap;

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use se_ecs::{ComponentRegistry, EntityId, IdAllocator, SerializedComponents, find_entity};

use crate::CommandError;

/// Donne un [`EntityId`] à chaque entité de scène (au moins un composant enregistré) qui n'en
/// a pas encore, ex. après un chargement de scène. Renvoie le nombre d'IDs attribués.
pub fn assign_ids(world: &mut World, registry: &ComponentRegistry) -> usize {
    let mut query = world.query::<(Entity, Option<&EntityId>)>();
    let mut max = 0;
    let mut missing = Vec::new();
    for (entity, id) in query.iter(world) {
        match id {
            Some(id) => max = max.max(id.0),
            None => missing.push(entity),
        }
    }
    missing.retain(|e| registry.has_any(world, *e));
    missing.sort_unstable_by_key(|e| e.index_u32());
    let mut alloc = *world.get_resource_or_insert_with(IdAllocator::default);
    alloc.reserve(EntityId(max));
    for entity in &missing {
        let id = alloc.allocate();
        world.entity_mut(*entity).insert(id);
    }
    world.insert_resource(alloc);
    missing.len()
}

/// Identifiants existants, triés.
#[must_use]
pub fn existing_ids(world: &mut World) -> Vec<EntityId> {
    let mut query = world.query::<&EntityId>();
    let mut ids: Vec<_> = query.iter(world).copied().collect();
    ids.sort_unstable();
    ids
}

pub(crate) fn format_ids(ids: &[EntityId]) -> String {
    if ids.is_empty() {
        return "aucun".to_owned();
    }
    let mut out: Vec<String> = ids.iter().take(50).map(ToString::to_string).collect();
    if ids.len() > 50 {
        out.push(format!("… ({} au total)", ids.len()));
    }
    out.join(", ")
}

/// Entité portant `id`.
///
/// # Errors
/// [`CommandError::EntityNotFound`] avec la liste des IDs existants.
pub fn entity_by_id(world: &mut World, id: EntityId) -> Result<Entity, CommandError> {
    let found = find_entity(world, id);
    found.ok_or_else(|| CommandError::EntityNotFound {
        id: id.0,
        existing: format_ids(&existing_ids(world)),
    })
}

/// Identifiant de `entity`, s'il en a un.
#[must_use]
pub fn id_of(world: &World, entity: Entity) -> Option<EntityId> {
    world.get::<EntityId>(entity).copied()
}

/// Photographie du monde : composants enregistrés de chaque entité identifiée, par ID.
/// Deux mondes équivalents donnent la même photographie (tests undo/redo, MCP).
///
/// # Errors
/// [`CommandError::Ecs`] si un composant n'est pas sérialisable.
pub fn world_snapshot(
    world: &mut World,
    registry: &ComponentRegistry,
) -> Result<BTreeMap<EntityId, SerializedComponents>, CommandError> {
    let mut query = world.query::<(Entity, &EntityId)>();
    let pairs: Vec<_> = query.iter(world).map(|(e, id)| (*id, e)).collect();
    let mut out = BTreeMap::new();
    for (id, entity) in pairs {
        out.insert(id, registry.serialize_entity(world, entity)?);
    }
    Ok(out)
}

pub(crate) fn present_components(
    world: &World,
    registry: &ComponentRegistry,
    entity: Entity,
) -> String {
    let names: Vec<String> = registry
        .serialize_entity(world, entity)
        .map(|c| c.into_keys().collect())
        .unwrap_or_default();
    if names.is_empty() {
        "aucun".to_owned()
    } else {
        names.join(", ")
    }
}

#[cfg(test)]
mod index_tests {
    #![allow(clippy::unwrap_used)]
    use se_ecs::EntityIndex;

    use super::*;

    #[test]
    fn index_is_fast_after_first_lookup_and_never_stale() {
        let mut world = World::new();
        let ids: Vec<Entity> = (1..=100).map(|i| world.spawn(EntityId(i)).id()).collect();
        assert_eq!(entity_by_id(&mut world, EntityId(5)).unwrap(), ids[4]);
        for i in 1..=100 {
            assert_eq!(
                entity_by_id(&mut world, EntityId(i)).unwrap(),
                ids[i as usize - 1]
            );
        }
        assert_eq!(world.resource::<EntityIndex>().rebuilds(), 1);
        // Supprimée : erreur lisible, jamais l'ancienne entité.
        world.despawn(ids[9]);
        let err = entity_by_id(&mut world, EntityId(10))
            .unwrap_err()
            .to_string();
        assert!(err.contains("10"), "{err}");
        // Nouvelle entité (index bevy réutilisé) : trouvée après une reconstruction.
        let fresh = world.spawn(EntityId(101)).id();
        assert_eq!(entity_by_id(&mut world, EntityId(101)).unwrap(), fresh);
        // ID déplacé sur une autre entité : la vérification le voit.
        world.entity_mut(ids[0]).insert(EntityId(500));
        let other = world.spawn(EntityId(1)).id();
        assert_eq!(entity_by_id(&mut world, EntityId(1)).unwrap(), other);
        assert_eq!(entity_by_id(&mut world, EntityId(500)).unwrap(), ids[0]);
    }
}
