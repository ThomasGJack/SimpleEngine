//! Phase 127 : objet tenu, main posée et regard, mesurés sur la pose finale.

#![allow(clippy::unwrap_used)]

use glam::Vec3;
use se_anim::{
    BONE_ALIASES, body_report, check_bone, entity_joint_positions, held_transforms, install_anim,
    load_skeleton_glb, step_sockets,
};
use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{
    Animator, BoneSocket, HandTarget, LookAt, Model3d, Parent, Reach, Transform3d, ensure_id,
};

fn assets() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn engine() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    install_anim(&mut engine, assets(), true).unwrap();
    engine
}

fn person(world: &mut World, model: &str, at: Vec3, yaw: f32) -> Entity {
    world
        .spawn((
            Transform3d {
                translation: at,
                rotation: Vec3::new(0.0, yaw, 0.0),
                ..Transform3d::IDENTITY
            },
            Model3d::new(model),
            Animator::new("repos"),
        ))
        .id()
}

fn joint(world: &World, e: Entity, name: &str) -> Vec3 {
    entity_joint_positions(world, e)
        .unwrap()
        .into_iter()
        .find(|(n, _)| n == name)
        .unwrap()
        .1
}

#[test]
fn a_held_item_stays_in_the_hand() {
    for (model, hand) in [
        ("models/personnage.glb", "main.G"),
        ("models/mixamo_demo.glb", ""),
    ] {
        let mut engine = engine();
        let world = &mut engine.world;
        let person = person(world, model, Vec3::new(3.0, 0.5, -2.0), 40.0);
        let id = ensure_id(world, person).unwrap();
        let sword = world
            .spawn((
                Transform3d::IDENTITY,
                BoneSocket::new("main_droite"),
                Parent {
                    id,
                    local: Some(se_ecs::LocalTransform::D3(Transform3d::IDENTITY)),
                },
            ))
            .id();
        se_ecs::refresh_attachments(world, sword);
        step_sockets(world);
        let forward = world.get::<Transform3d>(person).unwrap().forward();
        let t = *world.get::<Transform3d>(sword).unwrap();
        assert!((t.scale - Vec3::ONE).length() < 1e-5);
        if !hand.is_empty() {
            // La main droite du modèle (côté +X) : au creux de la paume, lame vers l'avant.
            let wrist = joint(world, person, hand);
            assert!(t.translation.distance(wrist) < 0.08, "{model}");
            let blade = t.quat() * Vec3::Y;
            assert!(blade.dot(forward) > 0.8, "{model} : lame {blade}");
        }
        // Le personnage bouge et tourne : l'épée le suit et garde sa place locale.
        engine.world.get_mut::<Animator>(person).unwrap().clip = "marche".into();
        for tick in 0..30 {
            let mut place = engine.world.get_mut::<Transform3d>(person).unwrap();
            place.translation.x += 0.07;
            place.rotation.y += 5.0;
            engine.tick();
            let world = &mut engine.world;
            let shown = held_transforms(world, 1.0)[&sword];
            let now = *world.get::<Transform3d>(sword).unwrap();
            if !hand.is_empty() {
                let gap = now.translation.distance(joint(world, person, hand));
                assert!(gap < 0.08, "tick {tick} : {gap}");
            }
            let ahead = shown.translation.distance(now.translation);
            assert!(ahead < 0.12, "{model} tick {tick} : affiché à {ahead} m");
            let local = world.get::<Parent>(sword).unwrap().local;
            assert_eq!(
                local,
                Some(se_ecs::LocalTransform::D3(Transform3d::IDENTITY)),
                "rien à renvoyer sur le réseau"
            );
        }
    }
}

#[test]
fn hands_touch_and_let_go() {
    let mut engine = engine();
    let world = &mut engine.world;
    let who = person(world, "models/personnage.glb", Vec3::ZERO, 0.0);
    let table = world.spawn(Transform3d::from_xyz(0.25, 1.05, -0.5)).id();
    let target = ensure_id(world, table).unwrap().0;
    world.entity_mut(who).insert(Reach {
        right: Some(HandTarget {
            target: Some(target),
            point: Vec3::ZERO,
            normal: Some(Vec3::Z),
            turn: None,
        }),
        ..Reach::default()
    });
    let mut last = joint(&engine.world, who, "main.G");
    let mut fastest = 0.0f32;
    for tick in 0..60 {
        // L'objet bouge doucement : la main le suit.
        if tick > 20 {
            engine
                .world
                .get_mut::<Transform3d>(table)
                .unwrap()
                .translation
                .y += 0.004;
        }
        engine.tick();
        let hand = joint(&engine.world, who, "main.G");
        fastest = fastest.max(hand.distance(last) / 0.05);
        last = hand;
        if tick >= 16 {
            let r = body_report(&engine.world, who).unwrap();
            assert_eq!(r["right"]["touching"], true, "tick {tick} : {r}");
            assert!(r["right"]["distance_m"].as_f64().unwrap() < 0.03, "{r}");
        }
    }
    assert!(fastest < 5.0, "geste humain : {fastest} m/s");
    // L'objet part : la main revient, sans saut.
    engine
        .world
        .get_mut::<Transform3d>(table)
        .unwrap()
        .translation
        .z = -3.0;
    for _ in 0..40 {
        engine.tick();
    }
    let r = body_report(&engine.world, who).unwrap();
    assert!(r["right"]["weight"].as_f64().unwrap() < 0.01, "{r}");
    // Demande retirée : plus aucun état, le personnage revient au chemin rapide du rendu.
    engine.world.entity_mut(who).remove::<Reach>();
    for _ in 0..10 {
        engine.tick();
    }
    assert!(body_report(&engine.world, who).is_none());
}

#[test]
fn the_head_follows_and_gives_up() {
    let mut engine = engine();
    let world = &mut engine.world;
    let who = person(world, "models/personnage.glb", Vec3::ZERO, 0.0);
    let other = person(
        world,
        "models/personnage.glb",
        Vec3::new(2.0, 0.0, -2.0),
        0.0,
    );
    let id = ensure_id(world, other).unwrap();
    world.entity_mut(who).insert(LookAt::entity(id.0));
    for _ in 0..30 {
        engine.tick();
    }
    let r = body_report(&engine.world, who).unwrap();
    // Même taille, à 45° sur sa droite : lacet −45°, regard à l'horizontale.
    assert!(
        (r["gaze"]["yaw"].as_f64().unwrap() + 45.0).abs() < 1.0,
        "{r}"
    );
    assert!(r["gaze"]["pitch"].as_f64().unwrap().abs() < 2.0, "{r}");
    let pose = se_anim::evaluate_entity(&engine.world, who, 0.0, None).unwrap();
    let head = pose.skeleton.node_index("tete").unwrap();
    let rest = se_anim::LocalPose::rest(&pose.skeleton)
        .globals(&pose.skeleton, glam::Mat4::IDENTITY)[head];
    let ahead = (pose.globals[head] * rest.inverse()).transform_vector3(Vec3::NEG_Z);
    let to = Vec3::new(2.0, 0.0, -2.0).normalize();
    assert!(
        ahead.normalize().angle_between(to).to_degrees() < 2.0,
        "{ahead}"
    );
    // Il passe derrière : plus de cou de chouette.
    engine
        .world
        .get_mut::<Transform3d>(other)
        .unwrap()
        .translation = Vec3::new(0.3, 0.0, 3.0);
    for _ in 0..40 {
        engine.tick();
    }
    let r = body_report(&engine.world, who).unwrap();
    assert_eq!(r["gaze"]["out_of_reach"], true, "{r}");
    assert!(r["gaze"]["weight"].as_f64().unwrap() < 0.01, "{r}");
}

#[test]
fn bones_are_named_simply() {
    for model in ["personnage", "mixamo_demo"] {
        let s = load_skeleton_glb(&assets().join(format!("models/{model}.glb"))).unwrap();
        for bone in BONE_ALIASES {
            check_bone(&s, bone).unwrap();
        }
        let e = check_bone(&s, "queue").unwrap_err();
        assert!(e.contains("main_droite"), "{e}");
    }
}
