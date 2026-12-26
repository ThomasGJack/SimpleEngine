//! Identifiants d'entité stables, indépendants des index réutilisés par l'ECS.
//!
//! Dans `se_ecs` depuis la phase 110 : le lien [`crate::Parent`] désigne une entité par son
//! ID. `se_command` les réexporte.

use std::collections::HashMap;

use crate::component::Component;
use crate::entity::Entity;
use crate::lifecycle::HookContext;
use crate::resource::Resource;
use crate::world::{DeferredWorld, World};
use serde::{Deserialize, Serialize};

use crate::ComponentRegistry;

/// Identifiant stable d'une entité (commandes, MCP, journal). Jamais réutilisé.
#[derive(
    Component, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
#[component(immutable, on_insert = index_id, on_discard = forget_id)]
pub struct EntityId(pub u64);

fn index_id(mut world: DeferredWorld<'_>, ctx: HookContext) {
    let Some(id) = world.get::<EntityId>(ctx.entity).copied() else {
        return;
    };
    if let Some(mut index) = world.get_resource_mut::<EntityIndex>()
        && index
            .map
            .insert(id, ctx.entity)
            .is_some_and(|e| e != ctx.entity)
    {
        index.shared_id = true;
    }
}

fn forget_id(mut world: DeferredWorld<'_>, ctx: HookContext) {
    let Some(id) = world.get::<EntityId>(ctx.entity).copied() else {
        return;
    };
    if let Some(mut index) = world.get_resource_mut::<EntityIndex>()
        && index.map.get(&id) == Some(&ctx.entity)
    {
        index.map.remove(&id);
    }
}

impl std::fmt::Display for EntityId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Prochain identifiant libre (ressource ECS). Commence à 1.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdAllocator {
    next: u64,
    /// Premier ID d'un autre éditeur : au-delà, rien n'est à nous.
    end: u64,
}

impl Default for IdAllocator {
    fn default() -> Self {
        Self {
            next: 1,
            end: u64::MAX,
        }
    }
}

impl IdAllocator {
    /// Allocateur dont le prochain ID sera `next`.
    #[must_use]
    pub fn starting_at(next: u64) -> Self {
        Self::within(next, u64::MAX)
    }

    /// Allocateur dont le prochain ID sera `next`, tenu dans une plage qui finit avant `end`
    /// (une plage par éditeur, phase 58) : les IDs des autres ne le font pas avancer.
    #[must_use]
    pub fn within(next: u64, end: u64) -> Self {
        Self {
            next: next.max(1),
            end,
        }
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
        if id.0 < self.end {
            self.next = self.next.max(id.0.saturating_add(1));
        }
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

/// Phase 102 : index `EntityId` → `Entity` (ressource ECS tenue par [`find_entity`]).
///
/// Chaque entrée est vérifiée avant usage (l'entité existe encore et porte bien cet ID) :
/// une entité supprimée, recréée ou renumérotée ne peut jamais donner un faux résultat.
/// Construit à la première recherche, il suit ensuite chaque ID posé ou retiré : un ID absent
/// se sait sans parcourir le monde (recréer 20 000 entités en vérifie autant).
#[derive(Resource, Debug, Default, Clone)]
pub struct EntityIndex {
    map: HashMap<EntityId, Entity>,
    rebuilds: u64,
    /// Deux entités ont porté le même ID : une absence se vérifie par un parcours.
    shared_id: bool,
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

/// Entité portant `id`, ou `None`.
pub fn find_entity(world: &mut World, id: EntityId) -> Option<Entity> {
    if let Some(index) = world.get_resource::<EntityIndex>() {
        match index.map.get(&id) {
            Some(&entity) if world.get::<EntityId>(entity) == Some(&id) => return Some(entity),
            None if !index.shared_id => return None,
            _ => {}
        }
    }
    // Première recherche, ou ID en double : un parcours reconstruit tout l'index.
    let mut query = world.query::<(Entity, &EntityId)>();
    let map: HashMap<EntityId, Entity> = query.iter(world).map(|(e, i)| (*i, e)).collect();
    let found = map.get(&id).copied();
    let shared_id = query.iter(world).count() > map.len();
    let mut index = world.get_resource_or_insert_with(EntityIndex::default);
    index.map = map;
    index.shared_id = shared_id;
    index.rebuilds += 1;
    found
}

/// Comme [`find_entity`] en lecture seule : l'index sert s'il est à jour, sinon le monde est
/// parcouru (sans reconstruire l'index).
#[must_use]
pub fn peek_entity(world: &World, id: EntityId) -> Option<Entity> {
    let index = world.get_resource::<EntityIndex>();
    index
        .and_then(|index| index.map.get(&id).copied())
        .filter(|e| world.get::<EntityId>(*e) == Some(&id))
        .or_else(|| {
            if index.is_some_and(|i| !i.shared_id && !i.map.contains_key(&id)) {
                return None;
            }
            world
                .iter_entities()
                .find(|e| e.get::<EntityId>() == Some(&id))
                .map(|e| e.id())
        })
}

/// Identifiant de `entity`, attribué maintenant si elle n'en a pas. `None` si l'entité
/// n'existe pas.
pub fn ensure_id(world: &mut World, entity: Entity) -> Option<EntityId> {
    world.get_entity(entity).ok()?;
    if let Some(id) = world.get::<EntityId>(entity) {
        return Some(*id);
    }
    // Un monde rempli sans commandes peut porter des IDs que l'allocateur ne connaît pas.
    if !world.contains_resource::<IdAllocator>() {
        let mut query = world.query::<&EntityId>();
        let max = query.iter(world).map(|i| i.0).max().unwrap_or(0);
        world.insert_resource(IdAllocator::starting_at(max.saturating_add(1)));
    }
    let id = world
        .get_resource_or_insert_with(IdAllocator::default)
        .allocate();
    world.entity_mut(entity).insert(id);
    Some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_index_follows_every_change_without_a_new_scan() {
        let mut world = World::new();
        let a = world.spawn(EntityId(1)).id();
        assert_eq!(find_entity(&mut world, EntityId(1)), Some(a));
        let b = world.spawn(EntityId(2)).id();
        assert_eq!(find_entity(&mut world, EntityId(2)), Some(b));
        assert_eq!(find_entity(&mut world, EntityId(3)), None);
        assert_eq!(peek_entity(&world, EntityId(3)), None);
        world.entity_mut(b).insert(EntityId(3));
        assert_eq!(find_entity(&mut world, EntityId(2)), None);
        assert_eq!(find_entity(&mut world, EntityId(3)), Some(b));
        world.despawn(a);
        assert_eq!(find_entity(&mut world, EntityId(1)), None);
        assert_eq!(world.resource::<EntityIndex>().rebuilds(), 1);
    }

    #[test]
    fn an_id_carried_twice_is_still_found_after_one_leaves() {
        let mut world = World::new();
        assert_eq!(find_entity(&mut world, EntityId(7)), None);
        let first = world.spawn(EntityId(7)).id();
        let second = world.spawn(EntityId(7)).id();
        world.despawn(second);
        assert_eq!(peek_entity(&world, EntityId(7)), Some(first));
        assert_eq!(find_entity(&mut world, EntityId(7)), Some(first));
    }
}
