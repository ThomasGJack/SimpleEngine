//! Liste des entités gardée d'une image à l'autre (phase 146).
//!
//! La Hiérarchie, la palette et la barre d'état lisent la même liste. Elle n'est refaite que si une
//! entité apparaît, disparaît, change de nom ou de parent : une scène de 100 000 objets ne coûte
//! presque rien tant que sa liste ne bouge pas.

use std::collections::BTreeSet;

use bevy_ecs::entity::Entity;
use bevy_ecs::prelude::{Added, Changed, Or, Query, With};
use bevy_ecs::system::SystemState;
use bevy_ecs::world::{World, WorldId};
use se_ecs::{EntityId, Name, Parent};

/// Ligne de l'arbre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    /// Identifiant.
    pub id: EntityId,
    /// Entité.
    pub entity: Entity,
    /// Profondeur dans l'arbre.
    pub depth: usize,
    /// Porte des enfants.
    pub parent: bool,
}

type Watch = SystemState<(
    Query<'static, 'static, (), Or<(Added<EntityId>, Changed<Name>, Changed<Parent>)>>,
    Query<'static, 'static, (), With<EntityId>>,
    Query<'static, 'static, (), With<Name>>,
    Query<'static, 'static, (), With<Parent>>,
)>;

/// Entités de la scène, en arbre.
#[derive(Default)]
pub struct Outline {
    watch: Option<(WorldId, Watch)>,
    counts: [usize; 3],
    rows: Vec<Row>,
    revision: u64,
    filter: String,
    /// Objets repliés, et l'arbre sans leurs enfants.
    folded: BTreeSet<EntityId>,
    unfolded: Option<(u64, Vec<Row>)>,
    /// Révision et lignes du dernier filtre.
    filtered: Option<(u64, Vec<Row>)>,
}

impl Outline {
    /// Met la liste à jour si la scène a changé. À appeler une fois par image.
    pub fn refresh(&mut self, world: &mut World) {
        let watch = match &mut self.watch {
            Some((id, watch)) if *id == world.id() => watch,
            slot => {
                self.counts = [usize::MAX; 3];
                &mut slot.insert((world.id(), SystemState::new(world))).1
            }
        };
        let Ok((changed, ids, names, parents)) = watch.get(world) else {
            return;
        };
        // Une suppression ne marque rien : les comptes la révèlent.
        let counts = [ids.iter().len(), names.iter().len(), parents.iter().len()];
        if changed.is_empty() && counts == self.counts {
            return;
        }
        self.counts = counts;
        self.rows = tree(world);
        self.revision += 1;
    }

    /// Lignes de l'arbre : chaque enfant sous son parent, le reste par identifiant.
    #[must_use]
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Change quand la liste change.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// `id` est replié : ses enfants sont cachés.
    #[must_use]
    pub fn is_folded(&self, id: EntityId) -> bool {
        self.folded.contains(&id)
    }

    /// Replie ou déplie `id`.
    pub fn fold(&mut self, id: EntityId, folded: bool) {
        let changed = if folded {
            self.folded.insert(id)
        } else {
            self.folded.remove(&id)
        };
        if changed {
            self.unfolded = None;
        }
    }

    /// Déplie tout ce qui cache `entity`.
    pub fn reveal(&mut self, world: &World, mut entity: Entity) {
        while let Some(parent) = se_ecs::parent_of(world, entity) {
            if let Some(id) = world.get::<EntityId>(parent) {
                self.fold(*id, false);
            }
            entity = parent;
        }
    }

    /// Lignes dont le nom contient chaque mot de `filter` (sans tenir compte des majuscules ni
    /// des accents), à plat ; tout l'arbre, sauf les branches repliées, si `filter` est vide.
    pub fn filtered(&mut self, world: &World, filter: &str) -> &[Row] {
        if filter.is_empty() {
            if self.folded.is_empty() {
                return &self.rows;
            }
            if self.unfolded.as_ref().is_none_or(|u| u.0 != self.revision) {
                let mut hidden_below = usize::MAX;
                let mut rows = Vec::with_capacity(self.rows.len());
                for row in &self.rows {
                    if row.depth > hidden_below {
                        continue;
                    }
                    hidden_below = if self.folded.contains(&row.id) {
                        row.depth
                    } else {
                        usize::MAX
                    };
                    rows.push(*row);
                }
                self.unfolded = Some((self.revision, rows));
            }
            return self.unfolded.as_ref().map_or(&[], |u| &u.1);
        }
        if self.filter != filter {
            filter.clone_into(&mut self.filter);
            self.filtered = None;
        }
        if self.filtered.as_ref().is_none_or(|f| f.0 != self.revision) {
            let mut rows: Vec<Row> = self
                .rows
                .iter()
                .filter(|row| {
                    world
                        .get::<Name>(row.entity)
                        .is_some_and(|n| crate::placing::matches(&n.0, filter))
                })
                .map(|row| Row { depth: 0, ..*row })
                .collect();
            rows.sort_unstable_by_key(|row| row.id);
            self.filtered = Some((self.revision, rows));
        }
        self.filtered.as_ref().map_or(&[], |f| &f.1)
    }
}

/// Arbre complet du monde.
fn tree(world: &mut World) -> Vec<Row> {
    let mut query = world.query::<(Entity, &EntityId)>();
    let mut entities: Vec<(EntityId, Entity)> = query.iter(world).map(|(e, id)| (*id, e)).collect();
    entities.sort_unstable();
    let mut rows = Vec::with_capacity(entities.len());
    let mut stack = Vec::new();
    for (_, entity) in entities {
        if se_ecs::parent_of(world, entity).is_some() {
            continue;
        }
        stack.push((entity, 0));
        while let Some((entity, depth)) = stack.pop() {
            let children = se_ecs::children_of(world, entity);
            if let Some(id) = world.get::<EntityId>(entity) {
                rows.push(Row {
                    id: *id,
                    entity,
                    depth,
                    parent: !children.is_empty(),
                });
            }
            stack.extend(children.into_iter().rev().map(|c| (c, depth + 1)));
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn the_list_follows_the_scene_and_stays_put_otherwise() {
        let mut world = World::new();
        let mut outline = Outline::default();
        let a = world.spawn((EntityId(1), Name("Arbre".into()))).id();
        let b = world.spawn((EntityId(2), Name("branche".into()))).id();
        outline.refresh(&mut world);
        assert_eq!(outline.rows().len(), 2);
        let revision = outline.revision();
        outline.refresh(&mut world);
        world.entity_mut(a).insert(se_ecs::Transform::default());
        outline.refresh(&mut world);
        assert_eq!(outline.revision(), revision, "rien à refaire");

        assert_eq!(outline.filtered(&world, "BR")[0].entity, a);
        world.get_mut::<Name>(b).unwrap().0 = "feuille".into();
        outline.refresh(&mut world);
        assert!(outline.revision() > revision);
        assert_eq!(outline.filtered(&world, "br").len(), 1);

        // Une entité remplacée par une autre : même nombre, autre liste.
        world.despawn(b);
        world.spawn(EntityId(3));
        outline.refresh(&mut world);
        assert_eq!(outline.rows()[1].id, EntityId(3));
        world.entity_mut(a).remove::<Name>();
        outline.refresh(&mut world);
        assert!(outline.filtered(&world, "br").is_empty());

        // Un autre projet : autre monde.
        let mut other = World::new();
        outline.refresh(&mut other);
        assert!(outline.rows().is_empty());
    }
}
