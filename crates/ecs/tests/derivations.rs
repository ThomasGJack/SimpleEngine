//! Phase 218 : nos dérivations donnent à l'ECS les mêmes réglages que celles d'origine.

#![allow(clippy::unwrap_used)]

use se_ecs::component::{Component, ComponentCloneBehavior, Mutable, StorageType};
use se_ecs::entity::{Entity, EntityHashMap};
use se_ecs::lifecycle::HookContext;
use se_ecs::prelude::{Event, IntoScheduleConfigs, Message, Messages, Resource};
use se_ecs::prelude::{On, Query, Res, ResMut, Schedule, ScheduleLabel, SystemSet};
use se_ecs::world::{DeferredWorld, World};
use se_ecs::{AttachedTo, Attachments, EntityId, Transform, Transform3d};

/// Vrai si `T` se modifie sur place.
fn is_mutable<T: Component>() -> bool {
    std::any::TypeId::of::<T::Mutability>() == std::any::TypeId::of::<Mutable>()
}

/// Vrai si la colonne de `T` garde la date de son dernier changement.
fn has_summary<T: Component>() -> bool {
    T::HAS_SUMMARY_TICK
}

#[derive(Component, Clone, Debug, PartialEq)]
struct Plain(u32);

#[derive(Component)]
struct NotClone;

#[derive(Component)]
#[component(storage = "SparseSet")]
enum Sparse<T: Send + Sync + 'static> {
    Value(T),
}

/// Fonctions appelées, dans l'ordre.
#[derive(Resource, Default)]
struct Calls(Vec<&'static str>);

#[derive(Component)]
#[component(on_add = added, on_insert = inserted, on_discard = discarded)]
#[component(on_remove = removed, on_despawn = despawned)]
struct Hooked;

fn note(mut world: DeferredWorld<'_>, what: &'static str) {
    world.resource_mut::<Calls>().0.push(what);
}
fn added(world: DeferredWorld<'_>, _: HookContext) {
    note(world, "add");
}
fn inserted(world: DeferredWorld<'_>, _: HookContext) {
    note(world, "insert");
}
fn discarded(world: DeferredWorld<'_>, _: HookContext) {
    note(world, "discard");
}
fn removed(world: DeferredWorld<'_>, _: HookContext) {
    note(world, "remove");
}
fn despawned(world: DeferredWorld<'_>, _: HookContext) {
    note(world, "despawn");
}

#[test]
fn settings_reach_the_ecs() {
    assert_eq!(Plain::STORAGE_TYPE, StorageType::Table);
    assert_eq!(Sparse::<u8>::STORAGE_TYPE, StorageType::SparseSet);
    assert_eq!(Calls::STORAGE_TYPE, StorageType::SparseSet);
    assert!(is_mutable::<Plain>() && is_mutable::<Calls>() && is_mutable::<Attachments>());
    assert!(!is_mutable::<EntityId>() && !is_mutable::<AttachedTo>());
    assert!(has_summary::<Transform>() && has_summary::<Transform3d>());
    assert!(!has_summary::<Plain>());
    assert!(matches!(
        Plain::clone_behavior(),
        ComponentCloneBehavior::Custom(_)
    ));
    assert!(matches!(
        NotClone::clone_behavior(),
        ComponentCloneBehavior::Default
    ));
    assert!(AttachedTo::relationship_accessor().is_some());
    assert!(Attachments::relationship_accessor().is_some());
    assert!(Plain::relationship_accessor().is_none());
    let mut world = World::new();
    let e = world.spawn(Sparse::Value(3_u8)).id();
    let Sparse::Value(v) = world.get::<Sparse<u8>>(e).unwrap();
    assert_eq!(*v, 3);
}

#[test]
fn hooks_run_in_order() {
    let mut world = World::new();
    world.init_resource::<Calls>();
    let e = world.spawn(Hooked).id();
    world.entity_mut(e).insert(Hooked);
    world.entity_mut(e).despawn();
    assert_eq!(
        world.resource::<Calls>().0,
        [
            "add", "insert", "discard", "insert", "despawn", "discard", "remove"
        ]
    );
}

#[test]
fn a_link_maps_its_entity() {
    let mut world = World::new();
    let (a, b) = (world.spawn_empty().id(), world.spawn_empty().id());
    let mut link = AttachedTo(a);
    let mut map: EntityHashMap<Entity> = [(a, b)].into_iter().collect();
    AttachedTo::map_entities(&mut link, &mut map);
    assert_eq!(link.0, b);
}

#[derive(Message)]
struct Shot(u32);

#[derive(Event)]
struct Boom(u32);

#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
struct Step;

#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
enum Order {
    First,
    Second,
}

#[test]
fn messages_events_and_labels_work() {
    let mut world = World::new();
    world.init_resource::<Messages<Shot>>();
    world.init_resource::<Calls>();
    world.insert_resource(Total(0));
    world.write_message(Shot(2));
    world.add_observer(|boom: On<Boom>, mut total: ResMut<Total>| total.0 += boom.0);
    world.trigger(Boom(40));
    let mut step = Schedule::new(Step);
    step.configure_sets((Order::First, Order::Second).chain());
    step.add_systems((
        (|mut calls: ResMut<Calls>| calls.0.push("second")).in_set(Order::Second),
        (|mut calls: ResMut<Calls>, shots: Res<Messages<Shot>>, mut total: ResMut<Total>| {
            calls.0.push("first");
            total.0 += shots
                .iter_current_update_messages()
                .map(|s| s.0)
                .sum::<u32>();
        })
        .in_set(Order::First),
    ));
    step.run(&mut world);
    assert_eq!(world.resource::<Calls>().0, ["first", "second"]);
    assert_eq!(world.resource::<Total>().0, 42);
}

#[derive(Resource)]
struct Total(u32);

#[test]
fn a_resource_is_found_by_systems() {
    let mut world = World::new();
    world.insert_resource(Total(1));
    world.spawn(Plain(2));
    let sum = world
        .run_system_cached(|total: Res<Total>, plain: Query<&Plain>| {
            total.0 + plain.iter().map(|p| p.0).sum::<u32>()
        })
        .unwrap();
    assert_eq!(sum, 3);
    assert_eq!(world.remove_resource::<Total>().unwrap().0, 1);
}
