//! Familles d'objets attachés (`Parent`, phase 110) : les membres d'une famille ne se cognent
//! pas entre eux. Un coffre fixé sur un camion ne pousse pas le camion qui le porte.

use std::collections::HashMap;
use std::sync::Arc;

use se_ecs::Attachments;
use se_ecs::entity::{Entity, EntityHash};
use se_ecs::relationship::RelationshipTarget;
use se_ecs::root_of;
use se_ecs::world::World;

/// Plus haut ancêtre de chaque entité attachée. Copie gratuite (partagée avec les règles de
/// contact du pas en cours).
#[derive(Debug, Clone, Default)]
pub(crate) struct Families(Arc<HashMap<Entity, Entity, EntityHash>>);

impl Families {
    /// Relit la famille de `entity` et de ses descendants ; `changed` reçoit ceux qui
    /// entrent dans une famille ou en sortent, et l'ancêtre quitté : à réveiller, sinon deux
    /// corps endormis resteraient l'un dans l'autre.
    pub(crate) fn refresh(&mut self, world: &World, entity: Entity, changed: &mut Vec<Entity>) {
        let root = Some(root_of(world, entity)).filter(|root| *root != entity);
        if self.0.get(&entity).copied() == root {
            return;
        }
        let families = Arc::make_mut(&mut self.0);
        match root {
            Some(root) => {
                families.insert(entity, root);
                changed.push(entity);
            }
            None => {
                changed.extend(families.remove(&entity));
                changed.push(entity);
            }
        }
        let children = world.get::<Attachments>(entity).into_iter();
        for child in children.flat_map(RelationshipTarget::iter) {
            self.refresh(world, child, changed);
        }
    }

    pub(crate) fn forget(&mut self, entity: Entity) {
        if self.0.contains_key(&entity) {
            Arc::make_mut(&mut self.0).remove(&entity);
        }
    }

    pub(crate) fn contains(&self, entity: Entity) -> bool {
        self.0.contains_key(&entity)
    }

    /// Ces deux entités sont-elles de la même famille ?
    pub(crate) fn same(&self, a: Entity, b: Entity) -> bool {
        let root = |e| self.0.get(&e).copied().unwrap_or(e);
        root(a) == root(b)
    }
}
