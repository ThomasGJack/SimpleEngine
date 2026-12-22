//! Phase 112 : systèmes sans conflit en parallèle, même état que l'un après l'autre.

#![allow(clippy::unwrap_used)]

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use bevy_ecs::prelude::*;
use se_core::{Engine, ParallelSystems, SystemFaults, TickPlan};
use se_ecs::Transform3d;

#[derive(Component, Debug, Clone, Copy, PartialEq)]
struct Speed(f32);
#[derive(Component, Debug, Clone, Copy, PartialEq)]
struct Heat(f32);
#[derive(Component, Debug, Clone, Copy, PartialEq)]
struct Age(u32);
#[derive(Component, Debug, Clone, Copy, PartialEq)]
struct Spark(u32);
#[derive(Resource, Debug, Default, PartialEq)]
struct Log(Vec<(u32, u32)>);

fn move_things(mut q: Query<(&mut Transform3d, &Speed)>) {
    for (mut t, s) in &mut q {
        t.translation.x += s.0 * 0.05;
    }
}

fn heat_up(mut q: Query<(&mut Heat, &Age)>) {
    for (mut h, a) in &mut q {
        h.0 = (h.0 * 1.01 + a.0 as f32).sin();
    }
}

fn slow_down(mut q: Query<(&mut Speed, &Transform3d)>) {
    for (mut s, t) in &mut q {
        s.0 *= 1.0 - (t.translation.x * 0.001).abs().min(0.5);
    }
}

fn grow_old(mut q: Query<&mut Age>) {
    for mut a in &mut q {
        a.0 += 1;
    }
}

fn spark(mut commands: Commands, q: Query<(Entity, &Age), Without<Spark>>) {
    for (e, a) in &q {
        if (a.0 + e.index().index()) % 7 == 0 {
            commands.spawn((Spark(a.0), Age(0)));
        }
    }
}

fn glow(mut commands: Commands, q: Query<(Entity, &Heat)>) {
    for (e, h) in &q {
        if h.0 > 0.98 {
            commands.spawn((Spark(1000), Transform3d::from_xyz(h.0, 0.0, 0.0)));
            commands.entity(e).insert(Heat(-1.0));
        }
    }
}

fn die(mut commands: Commands, q: Query<(Entity, &Age), With<Spark>>) {
    for (e, a) in &q {
        if a.0 > 5 {
            commands.entity(e).despawn();
        }
    }
}

fn note(mut log: ResMut<Log>, sparks: Query<&Spark>) {
    let sum = sparks.iter().fold(0u32, |s, x| s.wrapping_add(x.0));
    log.0.push((sparks.iter().count() as u32, sum));
}

fn exclusive(world: &mut World) {
    let n = world.query::<&Spark>().iter(world).count() as f32;
    for mut h in world.query::<&mut Heat>().iter_mut(world) {
        h.0 += n * 1e-4;
    }
}

fn game(mode: ParallelSystems) -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    engine.world.insert_resource(Log::default());
    for i in 0..500u32 {
        engine.world.spawn((
            Transform3d::from_xyz(i as f32, 0.0, 0.0),
            Speed(i as f32 * 0.1),
            Heat(i as f32 * 0.01),
            Age(i % 5),
        ));
    }
    engine.set_parallel_systems(mode);
    engine.add_fixed_systems((move_things, heat_up));
    engine.add_fixed_systems(spark);
    engine.add_fixed_systems((slow_down, grow_old));
    engine.add_fixed_systems((glow, die));
    engine.add_fixed_systems(note);
    engine.add_fixed_systems(exclusive);
    engine
}

/// Tout l'état, numéros d'entités compris.
fn state(engine: &mut Engine) -> String {
    let mut rows: Vec<String> = engine
        .world
        .query::<(
            Entity,
            Option<&Transform3d>,
            Option<&Speed>,
            Option<&Heat>,
            Option<&Age>,
            Option<&Spark>,
        )>()
        .iter(&engine.world)
        .map(|r| format!("{r:?}"))
        .collect();
    rows.push(format!("{:?}", engine.world.resource::<Log>()));
    rows.join("\n")
}

#[test]
fn parallel_systems_give_the_same_state_to_the_bit() {
    let mut reference = game(ParallelSystems::Never);
    reference.run_ticks(60);
    let expected = state(&mut reference);
    assert!(reference.world.resource::<Log>().0.iter().any(|l| l.0 > 0));
    for run in 0..8 {
        let mut engine = game(ParallelSystems::Always);
        engine.run_ticks(60);
        assert!(engine.world.resource::<TickPlan>().parallel);
        assert!(
            state(&mut engine) == expected,
            "essai {run} : l'état dépend de l'ordre d'exécution"
        );
    }
}

#[test]
fn the_plan_groups_only_systems_without_conflict() {
    let mut engine = game(ParallelSystems::Never);
    engine.tick();
    let plan = engine.world.resource::<TickPlan>().clone();
    let wave = |name: &str| {
        plan.waves
            .iter()
            .position(|w| w.iter().any(|s| s == name))
            .unwrap_or_else(|| panic!("{name} absent de {plan:?}"))
    };
    assert_eq!(wave("move_things"), wave("heat_up"), "{plan:?}");
    // Même donnée écrite et lue, ou deux systèmes à commandes : l'un après l'autre.
    assert!(wave("move_things") < wave("slow_down"), "{plan:?}");
    assert!(wave("spark") < wave("glow") && wave("glow") < wave("die"));
    assert_eq!(plan.waves.last().unwrap(), &["exclusive"]);
    assert!(!plan.parallel);
}

static MET: AtomicU32 = AtomicU32::new(0);

/// Attend l'autre système : impossible s'ils tournent l'un après l'autre.
fn meet() {
    MET.fetch_add(1, Ordering::SeqCst);
    let start = Instant::now();
    while MET.load(Ordering::SeqCst) < 2 {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "l'autre n'est pas venu"
        );
        std::thread::yield_now();
    }
}

fn left(_: Query<&mut Heat>) {
    meet();
}

fn right(_: Query<&mut Age>) {
    meet();
}

#[test]
fn two_systems_without_conflict_really_run_together() {
    if se_core::worker_threads() < 2 {
        return;
    }
    let mut engine = Engine::new(20.0).unwrap();
    engine.set_parallel_systems(ParallelSystems::Always);
    engine.add_fixed_systems((left, right));
    engine.tick();
    assert!(
        engine
            .world
            .resource::<SystemFaults>()
            .iter()
            .next()
            .is_none()
    );
}

fn broken(_: Query<&mut Heat>) {
    panic!("four en panne");
}

#[test]
fn a_panic_on_another_thread_stops_only_its_system() {
    let mut engine = game(ParallelSystems::Always);
    engine.add_fixed_systems((broken, grow_old));
    engine.run_ticks(10);
    let faults: Vec<_> = engine
        .world
        .resource::<SystemFaults>()
        .iter()
        .map(|f| (f.system.clone(), f.message.clone(), f.disabled))
        .collect();
    assert_eq!(
        faults,
        [("broken".to_owned(), "four en panne".to_owned(), true)]
    );
    assert_eq!(engine.disabled_systems(), ["broken"]);
    assert_eq!(engine.world.resource::<Log>().0.len(), 10);
}
