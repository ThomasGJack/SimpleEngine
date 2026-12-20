//! Identifiants d'entité stables, indépendants des index réutilisés par `bevy_ecs`.

use std::collections::BTreeMap;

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

/// Entité portant `id`.
///
/// # Errors
/// [`CommandError::EntityNotFound`] avec la liste des IDs existants.
pub fn entity_by_id(world: &mut World, id: EntityId) -> Result<Entity, CommandError> {
    let mut query = world.query::<(Entity, &EntityId)>();
    if let Some((entity, _)) = query.iter(world).find(|(_, i)| **i == id) {
        return Ok(entity);
    }
    Err(CommandError::EntityNotFound {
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
