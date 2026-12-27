//! Foulée dans le moteur (phase 190) : le composant `Stride` seul, posé sur une entité que le
//! jeu déplace, avec le sol du monde physique.
#![allow(clippy::unwrap_used)]

use glam::{DVec3, Mat4, Quat, Vec3};
use se_anim::gait::{GaitRecorder, GaitReport};
use se_anim::{Stride, evaluate_entity, install_anim, torso_place};
use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::{Model3d, Transform3d};
use se_physics::{CharacterController, CharacterMotion, Collider3d, ColliderShape3d};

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

/// Un personnage neuf ou importé, petit ou grand, conduit comme par le modèle de jeu : la touche
/// tenue devient la vitesse voulue du contrôleur, rien d'autre. Il monte un escalier, tourne à
/// l'étage et s'arrête.
#[test]
fn keys_alone_make_anyone_walk() {
    const RISE: f32 = 0.17;
    const TREAD: f32 = 0.30;
    const FIRST: f32 = 9.0;
    let ground = |p: Vec3| {
        let up = ((-p.z - FIRST) / TREAD).floor() + 1.0;
        up.clamp(0.0, 8.0) * RISE
    };
    let mut bad = Vec::new();
    for (model, scale) in [
        ("models/personnage.glb", 0.68),
        ("models/personnage.glb", 1.2),
        ("models/mixamo_demo.glb", 1.0),
    ] {
        for (speed, motion) in [
            (1.4, CharacterMotion::Nervous),
            (1.4, CharacterMotion::Realistic),
            (6.0, CharacterMotion::Nervous),
            (6.0, CharacterMotion::Realistic),
        ] {
            let mut e = engine();
            se_physics::install_physics3d(&mut e, se_physics::Physics3dConfig::default()).unwrap();
            slab(&mut e, Vec3::new(0.0, -0.5, 0.0), [60.0, 0.5, 60.0]);
            for i in 0..8 {
                let half = RISE * (i + 1) as f32 / 2.0;
                let front = FIRST + i as f32 * TREAD;
                slab(
                    &mut e,
                    Vec3::new(0.0, half, -(front + 20.0)),
                    [40.0, half, 20.0],
                );
            }
            let who = walker(&mut e, Vec3::ZERO);
            {
                let mut entity = e.world.entity_mut(who);
                entity.get_mut::<Model3d>().unwrap().model = model.to_owned();
                entity.get_mut::<Transform3d>().unwrap().scale = Vec3::splat(scale);
                let mut keys = CharacterController::default();
                keys.config.motion = motion;
                entity.insert(keys);
            }
            let step = e.step().as_secs_f32();
            let up = (FIRST + 8.0 * TREAD + 3.0) / speed + 1.0;
            let mut recorder: Option<GaitRecorder> = None;
            let mut backward = 0;
            for tick in 0..((up + 4.0) / step) as usize {
                let now = tick as f32 * step;
                let wish = match now - up {
                    t if t < 0.0 => Vec3::NEG_Z,
                    t if t < 2.0 => Vec3::X,
                    _ => Vec3::ZERO,
                };
                let mut keys = e.world.get_mut::<CharacterController>(who).unwrap();
                keys.input.wish = wish * speed;
                let was = *e.world.get::<Transform3d>(who).unwrap();
                e.tick();
                let is = *e.world.get::<Transform3d>(who).unwrap();
                for i in 0..FRAMES {
                    let alpha = i as f32 / FRAMES as f32;
                    let mut shown = is;
                    shown.set_position(was.position().lerp(is.position(), f64::from(alpha)));
                    let turn = (is.rotation.y - was.rotation.y + 540.0).rem_euclid(360.0) - 180.0;
                    shown.rotation.y = was.rotation.y + turn * alpha;
                    let pose = evaluate_entity(&e.world, who, alpha * step, Some(shown)).unwrap();
                    recorder
                        .get_or_insert_with(|| {
                            GaitRecorder::new(pose.skeleton.clone(), None, step / FRAMES as f32)
                                .unwrap()
                        })
                        .push(&pose.globals, pose.root, pose.origin, &ground);
                    let side = |a: &str, b: &str| pose.position(a).or_else(|| pose.position(b));
                    // Les côtés du personnage du moteur sont nommés comme vus de face.
                    let left = side("cuisse.D", "mixamorig:LeftUpLeg").unwrap();
                    let right = side("cuisse.G", "mixamorig:RightUpLeg").unwrap();
                    let ahead = Vec3::Y.cross(right - left);
                    backward += usize::from(
                        wish != Vec3::ZERO && now > 0.5 && now < up && ahead.dot(wish) < 0.0,
                    );
                }
            }
            let r = recorder.unwrap().report().unwrap();
            // Une vitesse qui change d'un coup emporte le corps entier, appuis compris.
            let held = |f: &&se_anim::gait::Footfall| {
                let end = f.end_s.unwrap_or(f32::MAX);
                let key = |at: f32| f.start_s < at + 0.15 && end > at - 0.05;
                motion == CharacterMotion::Realistic || !(key(0.0) || key(up) || key(up + 2.0))
            };
            let slip = r.footfalls.iter().filter(held).map(|f| f.slip_cm);
            let slip = slip.fold(0.0, f32::max);
            let height = e.world.get::<Transform3d>(who).unwrap().translation.y;
            // Un escalier pris à 6 m/s n'a pas de mesure humaine : le pied y ripe un peu.
            let most = if speed < 2.0 { 1.0 } else { 2.5 };
            if slip > most || backward > 0 || (height - 8.0 * RISE).abs() > 0.05 {
                bad.push(format!(
                    "{model} ×{scale}, {speed} m/s, {motion:?} : glisse de {slip:.2} cm, \
                     {backward} images à reculons, monté à {height:.2} m"
                ));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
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

/// Le buste garde ses épaules de niveau, debout comme en marche, sur les deux corps du moteur.
#[test]
fn the_bust_does_not_lean_to_one_side() {
    for model in ["models/personnage.glb", "models/corps_reference.glb"] {
        let mut engine = engine();
        slab(&mut engine, Vec3::new(0.0, -0.5, 0.0), [20.0, 0.5, 20.0]);
        let who = walker(&mut engine, Vec3::ZERO);
        engine.world.get_mut::<Model3d>(who).unwrap().model = model.into();
        let step = engine.step().as_secs_f32();
        for tick in 0..60 {
            if tick > 20 {
                engine
                    .world
                    .get_mut::<Transform3d>(who)
                    .unwrap()
                    .translation
                    .z -= 1.3 * step;
            }
            engine.tick();
            let right = torso_place(&engine.world, who).unwrap().turn * Vec3::X;
            let lean = right.y.asin().to_degrees().abs();
            assert!(lean < 8.0, "{model}, tick {tick} : {lean}°");
        }
    }
}
