//! Foulée dans le moteur (phase 190) : le composant `Stride` seul, posé sur une entité que le
//! jeu déplace, avec le sol du monde physique.
#![allow(clippy::unwrap_used)]

use glam::{DVec3, Mat4, Quat, Vec3};
use se_anim::gait::{GaitRecorder, GaitReport};
use se_anim::{Stride, evaluate_entity, install_anim};
use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::{Model3d, Transform3d};
use se_physics::{Collider3d, ColliderShape3d};

const FRAMES: usize = 6;

fn engine() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    let assets = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets");
    install_anim(&mut engine, assets, true).unwrap();
    engine
}

fn slab(engine: &mut Engine, at: Vec3, half: [f32; 3]) -> Entity {
    engine
        .world
        .spawn((
            Transform3d::from_xyz(at.x, at.y, at.z),
            Collider3d::new(ColliderShape3d::Box {
                half_extents: half.into(),
            }),
        ))
        .id()
}

fn walker(engine: &mut Engine, at: Vec3) -> Entity {
    engine
        .world
        .spawn((
            Transform3d::from_xyz(at.x, at.y, at.z),
            Model3d::new("models/personnage.glb"),
            Stride::default(),
        ))
        .id()
}

/// Fait vivre la scène : `place(t)` donne la place du personnage, `more` déplace le reste.
/// Mesure les poses affichées entre deux ticks.
fn live(
    engine: &mut Engine,
    who: Entity,
    seconds: f32,
    place: &dyn Fn(f32) -> (DVec3, f32),
    more: &mut dyn FnMut(&mut Engine, f32),
    ground: &dyn Fn(Vec3, f32) -> f32,
) -> GaitReport {
    let step = engine.step().as_secs_f32();
    let mut recorder: Option<GaitRecorder> = None;
    let put = |engine: &mut Engine, t: f32| {
        let (at, yaw) = place(t);
        let mut transform = engine.world.get_mut::<Transform3d>(who).unwrap();
        transform.set_position(at);
        transform.rotation.y = yaw.to_degrees();
    };
    put(engine, 0.0);
    for tick in 1..=(seconds / step) as usize {
        let now = tick as f32 * step;
        more(engine, now);
        put(engine, now);
        engine.tick();
        for i in 0..FRAMES {
            let alpha = i as f32 / FRAMES as f32;
            let time = now - step + alpha * step;
            let ((a, from), (b, to)) = (place(now - step), place(now));
            let mut shown = *engine.world.get::<Transform3d>(who).unwrap();
            shown.set_position(a.lerp(b, f64::from(alpha)));
            shown.rotation.y = (from + (to - from) * alpha).to_degrees();
            let pose = evaluate_entity(&engine.world, who, alpha * step, Some(shown)).unwrap();
            let recorder = recorder.get_or_insert_with(|| {
                GaitRecorder::new(pose.skeleton.clone(), None, step / FRAMES as f32).unwrap()
            });
            if time > 2.0 {
                recorder.push(&pose.globals, pose.root, pose.origin, &|p| ground(p, time));
            }
        }
    }
    recorder.unwrap().report().unwrap()
}

#[test]
fn a_component_is_enough_to_walk() {
    let mut e = engine();
    slab(&mut e, Vec3::new(0.0, -0.5, 0.0), [50.0, 0.5, 50.0]);
    let who = walker(&mut e, Vec3::ZERO);
    let place = |t: f32| (DVec3::new(0.0, 0.0, f64::from(-1.11 * t)), 0.0);
    let r = live(&mut e, who, 8.0, &place, &mut |_, _| {}, &|_, _| 0.0);
    assert!((r.cadence_steps_min.unwrap() - 102.0).abs() < 6.0, "{r:?}");
    assert!(r.worst_slip_cm <= 1.0 && r.sunk_cm < 1.2, "{r:?}");
}

#[test]
fn feet_stay_on_a_floor_that_moves() {
    let mut e = engine();
    let start = Vec3::new(0.0, -0.5, 0.0);
    let deck = slab(&mut e, start, [3.0, 0.5, 3.0]);
    let who = walker(&mut e, Vec3::ZERO);
    // Un plateau qui monte, avance et tourne ; le personnage reste debout dessus.
    let deck_at = |t: f32| {
        let t = (t - 1.0).max(0.0);
        (Vec3::new(1.2 * t, 0.4 * t, -0.5 * t), 0.3 * t)
    };
    let local = Vec3::new(0.8, 0.0, 0.3);
    let place = |t: f32| {
        let (at, yaw) = deck_at(t);
        let here = at + Quat::from_rotation_y(yaw) * local;
        (here.as_dvec3(), yaw)
    };
    let carry = |e: &mut Engine, t: f32| {
        let (at, yaw) = deck_at(t);
        let mut transform = e.world.get_mut::<Transform3d>(deck).unwrap();
        transform.translation = at + start;
        transform.rotation.y = yaw.to_degrees();
    };
    let step = e.step().as_secs_f32();
    let mut first: Vec<Vec3> = Vec::new();
    for tick in 1..=80 {
        let now = tick as f32 * step;
        carry(&mut e, now);
        let (at, yaw) = place(now);
        {
            let mut t = e.world.get_mut::<Transform3d>(who).unwrap();
            t.set_position(at);
            t.rotation.y = yaw.to_degrees();
        }
        e.tick();
        // Vus du plateau, à mi-chemin de l'image, les pieds ne bougent pas.
        for alpha in [0.0, 0.5, 1.0] {
            let time = now - step + alpha * step;
            let (a, b) = (place(now - step), place(now));
            let mut shown = Transform3d::default();
            shown.set_position(a.0.lerp(b.0, f64::from(alpha)));
            shown.rotation.y = (a.1 + (b.1 - a.1) * alpha).to_degrees();
            let pose = evaluate_entity(&e.world, who, alpha * step, Some(shown)).unwrap();
            let (deck, turn) = deck_at(time);
            let back = Mat4::from_rotation_translation(Quat::from_rotation_y(turn), deck).inverse();
            let feet = ["pied.G", "pied.D"]
                .map(|foot| back.transform_point3(pose.position(foot).unwrap()));
            if first.is_empty() {
                first = feet.to_vec();
            }
            for (at, first) in feet.iter().zip(&first) {
                assert!(
                    (*at - *first).length() < 0.01,
                    "à {time:.2} s : {at}, posé en {first}"
                );
            }
        }
    }
}

#[test]
fn a_seated_or_missing_stride_costs_nothing() {
    let mut e = engine();
    let who = walker(&mut e, Vec3::ZERO);
    e.tick();
    assert!(e.world.get::<se_anim::stride::StrideState>(who).is_some());
    e.world.get_mut::<Stride>(who).unwrap().enabled = false;
    e.tick();
    assert!(e.world.get::<se_anim::stride::StrideState>(who).is_none());
}

/// Coût de 100 personnages : pas de temps et images. Lancé à la main, en version optimisée.
#[test]
#[ignore = "mesure : cargo test --release -p se_anim --test foulee_moteur -- --ignored --nocapture"]
#[allow(clippy::print_stdout)]
fn cost_of_a_hundred() {
    let mut e = engine();
    slab(&mut e, Vec3::new(0.0, -0.5, 0.0), [100.0, 0.5, 100.0]);
    let all: Vec<Entity> = (0..100)
        .map(|i| {
            walker(
                &mut e,
                Vec3::new((i % 10) as f32 * 2.0, 0.0, (i / 10) as f32 * 2.0),
            )
        })
        .collect();
    let animated: Vec<Entity> = (0..100)
        .map(|i| {
            let place = Transform3d::from_xyz((i % 10) as f32 * 2.0, 0.0, 30.0);
            let anim = se_ecs::Animator::new("marche");
            e.world
                .spawn((place, Model3d::new("models/personnage.glb"), anim))
                .id()
        })
        .collect();
    let tick = |e: &mut Engine| {
        for &who in &all {
            let mut t = e.world.get_mut::<Transform3d>(who).unwrap();
            t.translation.z -= 0.1;
        }
        let start = std::time::Instant::now();
        e.tick();
        start.elapsed().as_secs_f64() * 1e3
    };
    for _ in 0..40 {
        tick(&mut e);
    }
    let with: f64 = (0..100).map(|_| tick(&mut e)).sum::<f64>() / 100.0;
    let image = |e: &Engine, who: &[Entity]| {
        let list: Vec<_> = who
            .iter()
            .map(|&w| (w, *e.world.get::<Transform3d>(w).unwrap()))
            .collect();
        let start = std::time::Instant::now();
        for _ in 0..50 {
            std::hint::black_box(se_anim::entity_palettes(&e.world, &list, 0.02));
        }
        start.elapsed().as_secs_f64() * 1e3 / 50.0
    };
    println!(
        "image : foulée {:.3} ms, clip {:.3} ms",
        image(&e, &all),
        image(&e, &animated)
    );
    for &w in &all {
        e.world.get_mut::<Stride>(w).unwrap().enabled = false;
    }
    tick(&mut e);
    let without: f64 = (0..100).map(|_| tick(&mut e)).sum::<f64>() / 100.0;
    println!("tick : {with:.3} ms avec, {without:.3} ms sans");
}
