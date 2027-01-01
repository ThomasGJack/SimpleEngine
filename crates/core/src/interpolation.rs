//! Interpolation du rendu entre deux ticks logiques.
//!
//! La logique tourne à pas fixe (20 Hz par défaut) mais l'écran se rafraîchit plus vite :
//! on garde le `Transform` du tick précédent et le rendu affiche un mélange des deux.

use rayon::prelude::*;
use se_ecs::change_detection::{ContiguousMut, ContiguousRef, DetectChangesMut, Tick};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::{QueryState, Without};
use se_ecs::resource::Resource;
use se_ecs::world::{EntityRef, Ref, World};
use se_ecs::{LocalTransform, Transform, Transform3d};

use crate::par::chunk_size;

/// `Transform` de l'entité au tick précédent. Géré par le moteur, jamais sauvegardé.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct PreviousTransform(pub Transform);

/// `Transform3d` de l'entité au tick précédent. Géré par le moteur, jamais sauvegardé.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct PreviousTransform3d(pub Transform3d);

/// Objets comparés d'un bloc par un fil : en dessous, un seul fil va plus vite.
const SNAPSHOT_CHUNK: usize = 16_384;

/// Requêtes du snapshot, gardées d'un tick à l'autre (phase 101 : créer une requête
/// alloue ; une requête gardée ne réalloue que si de nouveaux archétypes apparaissent).
struct SnapshotQueries<T, P>
where
    T: Component,
    P: Component<Mutability = se_ecs::component::Mutable>,
{
    both: QueryState<(Ref<'static, T>, &'static mut P)>,
    missing: QueryState<(Entity, &'static T), Without<P>>,
}

impl<T, P> SnapshotQueries<T, P>
where
    T: Component<Mutability = se_ecs::component::Mutable> + Copy + PartialEq,
    P: Component<Mutability = se_ecs::component::Mutable>,
{
    fn new(world: &mut World) -> Self {
        Self {
            both: world.query(),
            missing: world.query_filtered(),
        }
    }

    /// Copie le transform dans son « précédent » : seulement les entités dont le transform a
    /// changé depuis `since` (toutes si `None`), puis ajoute les précédents manquants.
    ///
    /// Phase 112 : une table dont aucun transform n'a changé est sautée d'un coup (marque
    /// commune, `summary_tick`) ; les autres sont lues par tranches sur tous les cœurs.
    fn run(&mut self, world: &mut World, since: Option<Tick>, wrap: fn(T) -> P, get: fn(&P) -> T) {
        world.last_change_tick_scope(since.unwrap_or_default(), |world| {
            // Les transforms sont rangés en tables : le parcours par tranches est toujours
            // possible.
            let Ok(tables) = self.both.query_mut(world).contiguous_iter_inner() else {
                return;
            };
            for (transforms, previous) in tables {
                let (transforms, ticks) = ContiguousRef::split(transforms);
                if since.is_some() && ticks.summary_tick_is_changed() == Some(false) {
                    continue;
                }
                let (last_run, this_run) = (ticks.last_run(), ticks.this_run());
                let (previous, mut marks) = ContiguousMut::bypass_change_detection_split(previous);
                let chunk = chunk_size(transforms.len(), SNAPSHOT_CHUNK);
                transforms
                    .par_chunks(chunk)
                    .zip(ticks.changed().par_chunks(chunk))
                    .zip(previous.par_chunks_mut(chunk))
                    .zip(marks.changed_mut().par_chunks_mut(chunk))
                    .for_each(|(((transforms, changed), previous), marks)| {
                        for (((transform, changed), previous), mark) in
                            transforms.iter().zip(changed).zip(previous).zip(marks)
                        {
                            if (since.is_none() || changed.is_newer_than(last_run, this_run))
                                && get(previous) != *transform
                            {
                                *previous = wrap(*transform);
                                *mark = this_run;
                            }
                        }
                    });
            }
        });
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
    tick: Tick,
    flat: SnapshotQueries<Transform, PreviousTransform>,
    three: SnapshotQueries<Transform3d, PreviousTransform3d>,
}

/// Copie le `Transform` courant de chaque entité dans son [`PreviousTransform`]
/// (ajouté s'il manque), idem pour `Transform3d`. Appelé par [`crate::Engine::tick`] avant
/// les systèmes.
///
/// Phase 98 : seules les entités dont le transform a changé depuis l'appel précédent sont
/// lues (détection de changement de l'ECS). Phase 112 : un million d'objets immobiles ne
/// coûtent plus rien, leur table porte une marque commune. Phase 101 : aucune allocation une fois
/// chaud (requêtes gardées dans une ressource).
pub fn snapshot_previous_transforms(world: &mut World) {
    if world.contains_resource::<SnapshotState>() {
        world.resource_scope(|world, mut state: se_ecs::world::Mut<SnapshotState>| {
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

/// Pose montrée à la place de la vraie (accident au ralenti). La simulation n'en tient pas
/// compte, et rien ne l'enregistre. Poser aussi une marque de changement sur
/// [`PreviousTransform3d`] quand elle apparaît, change ou disparaît : voir [`show_at`].
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct ShownPose {
    /// Pose du tick précédent.
    pub before: Transform3d,
    /// Pose du tick courant.
    pub now: Transform3d,
}

/// Montre `entity` et ce qui lui est attaché à `pose` jusqu'au prochain appel ; `None` : de
/// nouveau à leur vraie place.
pub fn show_at(world: &mut World, entity: Entity, pose: Option<Transform3d>) {
    show_tree(world, entity, pose, true);
}

/// Comme [`show_at`], sans interpolation depuis la pose précédente : `pose` est celle de l'image
/// qui va être dessinée.
pub fn show_now(world: &mut World, entity: Entity, pose: Transform3d) {
    show_tree(world, entity, Some(pose), false);
}

fn show_tree(world: &mut World, entity: Entity, pose: Option<Transform3d>, glide: bool) {
    if pose.is_none() && world.get::<ShownPose>(entity).is_none() {
        return;
    }
    show_one(world, entity, pose, glide);
    for child in se_ecs::children_of(world, entity) {
        let local = world.get::<se_ecs::Parent>(child).and_then(|p| p.local);
        let placed = pose
            .zip(local)
            .and_then(|(pose, local)| LocalTransform::D3(pose).compose(&local));
        let placed = match placed {
            Some(LocalTransform::D3(t)) => Some(t),
            _ => None,
        };
        show_tree(world, child, placed, glide);
    }
}

fn show_one(world: &mut World, entity: Entity, pose: Option<Transform3d>, glide: bool) {
    let Ok(mut entity) = world.get_entity_mut(entity) else {
        return;
    };
    let old = entity.get::<ShownPose>().copied();
    match (pose, old) {
        (None, None) => return,
        (None, Some(_)) => {
            entity.remove::<ShownPose>();
        }
        (Some(now), old) => {
            let before = old.filter(|_| glide).map_or(now, |o| o.now);
            if old == Some(ShownPose { before, now }) {
                return;
            }
            entity.insert(ShownPose { before, now });
        }
    }
    // Le rendu ne redessine que ce qui a changé.
    if let Some(mut previous) = entity.get_mut::<PreviousTransform3d>() {
        previous.set_changed();
    } else if let Some(mut current) = entity.get_mut::<Transform3d>() {
        current.set_changed();
    }
}

/// `Transform3d` à afficher pour `entity`, interpolé comme [`interpolated_transform`].
#[must_use]
pub fn interpolated_transform3d(entity: &EntityRef<'_>, alpha: f32) -> Option<Transform3d> {
    if let Some(shown) = entity.get::<ShownPose>() {
        return Some(shown.before.lerp(&shown.now, alpha.clamp(0.0, 1.0)));
    }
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
    use se_ecs::change_detection::DetectChanges;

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
    fn a_shown_pose_changes_the_picture_only() {
        let mut world = World::new();
        let car = world.spawn(Transform3d::from_xyz(5.0, 0.0, 0.0)).id();
        let seen = |world: &World, alpha| {
            interpolated_transform3d(&world.entity(car), alpha)
                .unwrap()
                .translation
                .x
        };
        show_at(&mut world, car, Some(Transform3d::from_xyz(1.0, 0.0, 0.0)));
        show_at(&mut world, car, Some(Transform3d::from_xyz(2.0, 0.0, 0.0)));
        assert_eq!(seen(&world, 0.5), 1.5);
        assert_eq!(world.get::<Transform3d>(car).unwrap().translation.x, 5.0);
        show_at(&mut world, car, None);
        assert_eq!(seen(&world, 0.5), 5.0);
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
