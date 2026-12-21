//! Identifiants d'entité stables, indépendants des index réutilisés par `bevy_ecs`.

use std::collections::{BTreeMap, HashMap};

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use se_ecs::{ComponentRegistry, SerializedComponents};
use serde::{Deserialize, Serialize};

use crate::CommandError;

/// Identifiant stable d'une entité (commandes, MCP, journal). Jamais réutilisé.
#[derive(
    Component, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct EntityId(pub u64);

impl std::fmt::Display for EntityId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Prochain identifiant libre (ressource ECS). Commence à 1.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdAllocator {
    next: u64,
}

impl Default for IdAllocator {
    fn default() -> Self {
        Self { next: 1 }
    }
}

impl IdAllocator {
    /// Allocateur dont le prochain ID sera `next` (plages d'IDs par éditeur, phase 58).
    #[must_use]
    pub fn starting_at(next: u64) -> Self {
        Self { next: next.max(1) }
    }

    /// Prochain ID qui sera distribué.
    #[must_use]
    pub fn peek(&self) -> u64 {
        self.next
    }

    /// Réserve un nouvel identifiant.
    pub fn allocate(&mut self) -> EntityId {
        let id = EntityId(self.next);
        self.next += 1;
        id
    }

    /// Garantit que `id` ne sera jamais redistribué.
    pub fn reserve(&mut self, id: EntityId) {
        self.next = self.next.max(id.0 + 1);
    }
}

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

fn format_ids(ids: &[EntityId]) -> String {
    if ids.is_empty() {
        return "aucun".to_owned();
    }
    let mut out: Vec<String> = ids.iter().take(50).map(ToString::to_string).collect();
    if ids.len() > 50 {
        out.push(format!("… ({} au total)", ids.len()));
    }
    out.join(", ")
}

/// Phase 102 : index `EntityId` → `Entity` (ressource ECS tenue par [`entity_by_id`]).
///
/// Chaque entrée est vérifiée avant usage (l'entité existe encore et porte bien cet ID) :
/// une entité supprimée, recréée ou renumérotée ne peut jamais donner un faux résultat.
/// Une entrée absente ou périmée reconstruit l'index en un seul parcours. Les scripts, le
/// MCP et les commandes passent ainsi d'un parcours de toutes les entités par appel à une
/// recherche directe.
#[derive(Resource, Debug, Default, Clone)]
pub struct EntityIndex {
    map: HashMap<EntityId, Entity>,
    rebuilds: u64,
}

impl EntityIndex {
    /// Reconstructions complètes depuis la création (mesure, tests).
    #[must_use]
    pub fn rebuilds(&self) -> u64 {
        self.rebuilds
    }

    /// Entrées connues.
    #[must_use]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// `true` si l'index est vide.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

/// Entité portant `id`.
///
/// # Errors
/// [`CommandError::EntityNotFound`] avec la liste des IDs existants.
pub fn entity_by_id(world: &mut World, id: EntityId) -> Result<Entity, CommandError> {
    if let Some(index) = world.get_resource::<EntityIndex>()
        && let Some(&entity) = index.map.get(&id)
        && world.get::<EntityId>(entity) == Some(&id)
    {
        return Ok(entity);
    }
    // Absente ou périmée : un parcours reconstruit tout l'index.
    let mut query = world.query::<(Entity, &EntityId)>();
    let map: HashMap<EntityId, Entity> = query.iter(world).map(|(e, i)| (*i, e)).collect();
    let found = map.get(&id).copied();
    let mut index = world.get_resource_or_insert_with(EntityIndex::default);
    index.map = map;
    index.rebuilds += 1;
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
