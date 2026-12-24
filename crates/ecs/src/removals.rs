//! Liste des composants retirés, vidée à chaque tick.
//!
//! `bevy_ecs` note chaque composant retiré pour les systèmes qui lisent `RemovedComponents`, et
//! attend qu'on vide cette liste. Une ressource sortie du monde puis remise
//! (`resource_scope`, `remove_resource`) y laisse aussi une ligne : sans ce ménage, un serveur
//! en garde des dizaines par tick, pour toujours.

use bevy_ecs::prelude::Resource;
use bevy_ecs::world::World;

/// Nombre de passages de [`forget_removals`] (ressource ECS).
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RemovalsForgotten(u64);

impl RemovalsForgotten {
    /// Nombre actuel, à garder par un lecteur jusqu'à sa prochaine lecture.
    #[must_use]
    pub fn count(world: &World) -> u64 {
        world.get_resource::<Self>().map_or(0, |f| f.0)
    }

    /// Vrai si des retraits ont pu être oubliés depuis une lecture faite à `count`. Un retrait
    /// reste lisible pendant un passage de [`forget_removals`], pas deux.
    #[must_use]
    pub fn missed_since(world: &World, count: u64) -> bool {
        Self::count(world) > count + 1
    }
}

/// Oublie les composants retirés avant l'appel précédent : ceux d'après restent lisibles par
/// `RemovedComponents` jusqu'au prochain. À appeler une fois par tick (`se_core::Engine` le
/// fait), ou par image dans un monde qui n'a pas de tick.
///
/// La détection de changement n'est pas touchée, contrairement à `World::clear_trackers`.
pub fn forget_removals(world: &mut World) {
    let last = world.last_change_tick();
    // La portée remet `last` en sortant.
    world.last_change_tick_scope(last, World::clear_trackers);
    world
        .get_resource_or_insert_with(RemovalsForgotten::default)
        .0 += 1;
}

#[cfg(test)]
mod tests {
    use bevy_ecs::change_detection::DetectChanges;
    use bevy_ecs::component::Component;

    use super::*;

    #[derive(Component)]
    struct Hat;

    #[derive(Resource, Default)]
    struct Box(u32);

    #[test]
    fn a_removal_is_readable_for_one_pass_then_forgotten() {
        let mut world = World::new();
        let e = world.spawn(Hat).id();
        let hat = world.component_id::<Hat>().unwrap();
        let kept = |world: &World| world.removed_components().get(hat).map_or(0, |m| m.len());
        world.entity_mut(e).remove::<Hat>();
        let read_at = RemovalsForgotten::count(&world);
        assert_eq!(kept(&world), 1);
        forget_removals(&mut world);
        assert_eq!(kept(&world), 1, "encore lisible au tick suivant");
        assert!(!RemovalsForgotten::missed_since(&world, read_at));
        forget_removals(&mut world);
        assert_eq!(kept(&world), 0);
        assert!(RemovalsForgotten::missed_since(&world, read_at));
    }

    #[test]
    fn a_resource_taken_out_every_tick_leaves_nothing_behind() {
        let mut world = World::new();
        world.init_resource::<Box>();
        let id = world.component_id::<Box>().unwrap();
        for _ in 0..1_000 {
            world.resource_scope(|_, mut b: bevy_ecs::world::Mut<Box>| b.0 += 1);
            forget_removals(&mut world);
        }
        let kept = world.removed_components().get(id).map_or(0, |m| m.len());
        assert!(kept <= 1, "{kept} retraits gardés");
    }

    #[test]
    fn change_detection_is_left_alone() {
        let mut world = World::new();
        let e = world.spawn(Hat).id();
        let last = world.last_change_tick();
        forget_removals(&mut world);
        assert_eq!(world.last_change_tick(), last);
        assert!(world.entity(e).get_ref::<Hat>().unwrap().is_changed());
    }
}
