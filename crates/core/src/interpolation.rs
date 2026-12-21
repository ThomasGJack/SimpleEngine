//! Interpolation du rendu entre deux ticks logiques.
//!
//! La logique tourne à pas fixe (20 Hz par défaut) mais l'écran se rafraîchit plus vite :
//! on garde le `Transform` du tick précédent et le rendu affiche un mélange des deux.

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::query::{Changed, QueryState, Without};
use bevy_ecs::resource::Resource;
use bevy_ecs::world::{EntityRef, Ref, World};
use se_ecs::{Transform, Transform3d};

/// `Transform` de l'entité au tick précédent. Géré par le moteur, jamais sauvegardé.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct PreviousTransform(pub Transform);

/// `Transform3d` de l'entité au tick précédent. Géré par le moteur, jamais sauvegardé.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct PreviousTransform3d(pub Transform3d);

/// Requêtes du snapshot, gardées d'un tick à l'autre (phase 101 : créer une requête
/// alloue ; une requête gardée ne réalloue que si de nouveaux archétypes apparaissent).
struct SnapshotQueries<T, P>
where
    T: Component,
    P: Component<Mutability = bevy_ecs::component::Mutable>,
{
    changed: QueryState<(Ref<'static, T>, &'static mut P), Changed<T>>,
    all: QueryState<(&'static T, &'static mut P)>,
    missing: QueryState<(Entity, &'static T), Without<P>>,
}

impl<T, P> SnapshotQueries<T, P>
where
    T: Component<Mutability = bevy_ecs::component::Mutable> + Copy + PartialEq,
    P: Component<Mutability = bevy_ecs::component::Mutable>,
{
    fn new(world: &mut World) -> Self {
        Self {
            changed: world.query_filtered(),
            all: world.query(),
            missing: world.query_filtered(),
        }
    }

    /// Copie le transform dans son « précédent » : seulement les entités dont le transform a
    /// changé depuis `since` (toutes si `None`), puis ajoute les précédents manquants.
    fn run(
        &mut self,
        world: &mut World,
        since: Option<bevy_ecs::change_detection::Tick>,
        wrap: fn(T) -> P,
        get: fn(&P) -> T,
    ) {
        match since {
            Some(tick) => world.last_change_tick_scope(tick, |world| {
                for (transform, mut previous) in self.changed.iter_mut(world) {
                    if get(&previous) != *transform {
                        *previous = wrap(*transform);
                    }
                }
            }),
            None => {
                for (transform, mut previous) in self.all.iter_mut(world) {
                    if get(&previous) != *transform {
                        *previous = wrap(*transform);
                    }
                }
            }
        }
        // Liste vide : aucune allocation.
        let batch: Vec<(Entity, P)> = self
            .missing
            .iter(world)
            .map(|(e, t)| (e, wrap(*t)))
            .collect();
        if !batch.is_empty() {
            world.insert_batch(batch);
        }
    }
}

/// État interne du snapshot (ressource) : tick ECS du dernier appel et requêtes gardées.
#[derive(Resource)]
struct SnapshotState {
    tick: bevy_ecs::change_detection::Tick,
    flat: SnapshotQueries<Transform, PreviousTransform>,
    three: SnapshotQueries<Transform3d, PreviousTransform3d>,
}

/// Copie le `Transform` courant de chaque entité dans son [`PreviousTransform`]
/// (ajouté s'il manque), idem pour `Transform3d`. Appelé par [`crate::Engine::tick`] avant
/// les systèmes.
///
/// Phase 98 : seules les entités dont le transform a changé depuis l'appel précédent sont
/// lues (détection de changement de l'ECS) ; un million d'objets immobiles ne coûtent plus
/// que la lecture de leurs marques de changement. Phase 101 : aucune allocation une fois
/// chaud (requêtes gardées dans une ressource).
pub fn snapshot_previous_transforms(world: &mut World) {
    if world.contains_resource::<SnapshotState>() {
        world.resource_scope(|world, mut state: bevy_ecs::world::Mut<SnapshotState>| {
            let since = Some(state.tick);
            let state = &mut *state;
            state.flat.run(world, since, PreviousTransform, |p| p.0);
            state.three.run(world, since, PreviousTransform3d, |p| p.0);
            // Tout changement à partir d'ici porte un tick plus récent que `tick`.
            state.tick = world.increment_change_tick();
        });
    } else {
        let mut flat = SnapshotQueries::new(world);
        let mut three = SnapshotQueries::new(world);
        flat.run(world, None, PreviousTransform, |p| p.0);
        three.run(world, None, PreviousTransform3d, |p| p.0);
        let tick = world.increment_change_tick();
        world.insert_resource(SnapshotState { tick, flat, three });
    }
}

/// `Transform3d` à afficher pour `entity`, interpolé comme [`interpolated_transform`].
#[must_use]
pub fn interpolated_transform3d(entity: &EntityRef<'_>, alpha: f32) -> Option<Transform3d> {
    let current = entity.get::<Transform3d>()?;
    Some(match entity.get::<PreviousTransform3d>() {
        Some(previous) => previous.0.lerp(current, alpha.clamp(0.0, 1.0)),
        None => *current,
    })
}

/// `Transform` à afficher pour `entity` : interpolé entre le tick précédent et le courant.
///
/// Sans `PreviousTransform` (entité créée depuis le dernier tick), renvoie le courant.
#[must_use]
pub fn interpolated_transform(entity: &EntityRef<'_>, alpha: f32) -> Option<Transform> {
    let current = entity.get::<Transform>()?;
    Some(match entity.get::<PreviousTransform>() {
        Some(previous) => previous.0.lerp(current, alpha.clamp(0.0, 1.0)),
        None => *current,
    })
}

#[cfg(test)]
mod tests {
    use bevy_ecs::change_detection::DetectChanges;

    use super::*;

    fn previous(world: &World, e: Entity) -> Transform3d {
        world.get::<PreviousTransform3d>(e).unwrap().0
    }

    #[test]
    fn snapshot_follows_changes_and_skips_still_objects() {
        let mut world = World::new();
        let still = world.spawn(Transform3d::from_xyz(1.0, 0.0, 0.0)).id();
        let moving = world.spawn(Transform3d::from_xyz(0.0, 0.0, 0.0)).id();
        snapshot_previous_transforms(&mut world);
        assert_eq!(previous(&world, still).translation.x, 1.0);
        for step in 1..=5 {
            // Modifié entre deux instantanés, hors de tout système (comme une commande MCP).
            world.get_mut::<Transform3d>(moving).unwrap().translation.x = step as f32;
            snapshot_previous_transforms(&mut world);
            assert_eq!(previous(&world, moving).translation.x, step as f32);
            assert_eq!(previous(&world, still).translation.x, 1.0);
        }
        // Immobile : aucune écriture, donc aucune marque de changement sur son précédent.
        let tick = world.read_change_tick();
        snapshot_previous_transforms(&mut world);
        let changed = world
            .entity(still)
            .get_ref::<PreviousTransform3d>()
            .unwrap()
            .last_changed();
        assert!(!changed.is_newer_than(tick, world.read_change_tick()));
        // Nouvelle entité : précédent ajouté au premier instantané.
        let late = world.spawn(Transform3d::from_xyz(9.0, 0.0, 0.0)).id();
        snapshot_previous_transforms(&mut world);
        assert_eq!(previous(&world, late).translation.x, 9.0);
    }

    #[test]
    fn snapshot_handles_2d_transforms() {
        let mut world = World::new();
        let e = world.spawn(Transform::from_xy(1.0, 2.0)).id();
        snapshot_previous_transforms(&mut world);
        world.get_mut::<Transform>(e).unwrap().translation.x = 5.0;
        snapshot_previous_transforms(&mut world);
        assert_eq!(
            world.get::<PreviousTransform>(e).unwrap().0.translation.x,
            5.0
        );
    }
}
