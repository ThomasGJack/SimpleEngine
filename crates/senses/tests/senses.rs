//! Phase 138 : la vue, l'ouïe et la mémoire, une par une.

#![allow(clippy::unwrap_used)]

use glam::{Vec2, Vec3};
use se_audio::{AudioEmitter, AudioOccluder};
use se_command::{EntityId, Noise, Noises, SenseEvent, Signal, Signals, assign_ids};
use se_core::{Engine, ReplayOptions, Session};
use se_ecs::entity::Entity;
use se_ecs::{Transform, Transform3d};
use se_nav::{CrowdSettings, NavConfig, build_nav_world};
use se_physics::{
    BodyKind, Collider, Collider3d, ColliderShape3d, CollisionLayer, Physics3d, Physics3dConfig,
    PhysicsConfig, RigidBody3d, StaticCollider3d, StaticShape3d, install_physics,
    install_physics3d,
};
use se_script::Player;
use se_senses::{
    Hearing, Mood, NoiseMaker, PerceivedBy, Perception, SeeThrough, Senses, Sight, level_at,
};

fn engine() -> Engine {
    let mut e = Engine::new(20.0).unwrap();
    se_script::register_script_component(&mut e.registry).unwrap();
    se_audio::register_audio_components(&mut e.registry).unwrap();
    install_physics(&mut e, PhysicsConfig::default()).unwrap();
    install_physics3d(&mut e, Physics3dConfig::default()).unwrap();
    se_senses::install(&mut e).unwrap();
    e
}

fn at(p: Vec3) -> Transform3d {
    Transform3d {
        translation: p,
        ..Transform3d::default()
    }
}

fn wall(e: &mut Engine, center: Vec3, half: Vec3) -> Entity {
    let shape = ColliderShape3d::Box { half_extents: half };
    e.world.spawn((at(center), Collider3d::new(shape))).id()
}

/// Un garde à l'origine, tourné vers −Z.
fn guard(e: &mut Engine, senses: Senses) -> Entity {
    e.world.spawn((at(Vec3::ZERO), senses)).id()
}

fn player(e: &mut Engine, p: Vec3) -> Entity {
    e.world.spawn((at(p), Player::default())).id()
}

fn run(e: &mut Engine, ticks: u64) {
    assign_ids(&mut e.world, &e.registry);
    e.run_ticks(ticks);
}

fn mind(e: &Engine, who: Entity) -> Perception {
    e.world.get::<Perception>(who).cloned().unwrap()
}

fn events(e: &Engine) -> Vec<SenseEvent> {
    let signals = e.world.resource::<Signals>();
    let (all, _) = signals.since(0);
    all.filter_map(|s| match s {
        Signal::Sense { event, .. } => Some(*event),
        _ => None,
    })
    .collect()
}

fn noise(e: &mut Engine, position: Vec3, loudness: f32) {
    e.world.resource_mut::<Noises>().push(Noise {
        position,
        loudness,
        kind: "test".into(),
        source: None,
        flat: false,
    });
}

#[test]
fn sight_has_a_range_an_angle_and_a_delay() {
    for (place, seen) in [
        (Vec3::new(0.0, 0.0, -10.0), true),
        // Hors de l'angle (120° : 60° de chaque côté).
        (Vec3::new(10.0, 0.0, 0.0), false),
        (Vec3::new(0.0, 0.0, 10.0), false),
        // Trop loin.
        (Vec3::new(0.0, 0.0, -30.0), false),
        // Dans le dos mais tout contre.
        (Vec3::new(0.0, 0.0, 1.0), true),
    ] {
        let mut e = engine();
        let g = guard(&mut e, Senses::default());
        player(&mut e, place);
        run(&mut e, 2);
        assert_eq!(mind(&e, g).mood, Mood::Calm, "pas en un éclair : {place}");
        run(&mut e, 40);
        let mood = mind(&e, g).mood;
        assert_eq!(mood == Mood::Alert, seen, "{place} : {mood:?}");
    }
}

#[test]
fn a_wall_hides_glass_does_not_and_a_low_wall_hides_half() {
    let look = |half: Vec3, center: Vec3, glass: bool| {
        let mut e = engine();
        let g = guard(&mut e, Senses::default());
        let p = player(&mut e, Vec3::new(0.0, 0.0, -10.0));
        let w = wall(&mut e, center, half);
        if glass {
            e.world.entity_mut(w).insert(SeeThrough {});
        }
        run(&mut e, 40);
        let viewer = se_senses::Body::of(&e.world, g).unwrap();
        let target = se_senses::Body::of(&e.world, p).unwrap();
        let l = se_senses::look(&e.world, &Sight::default(), &viewer, &target);
        assert_eq!(l.blocker.is_some(), l.blocker == Some(w));
        (mind(&e, g).mood, l.visible)
    };
    let full = Vec3::new(3.0, 1.5, 0.1);
    let mid = Vec3::new(0.0, 1.5, -5.0);
    assert_eq!(look(full, mid, false), (Mood::Calm, 0.0));
    assert_eq!(look(full, mid, true), (Mood::Alert, 1.0));
    // Muret de 1 m : on voit encore la tête et le milieu, pas les pieds.
    let (mood, visible) = look(Vec3::new(3.0, 0.5, 0.1), Vec3::new(0.0, 0.5, -5.0), false);
    assert_eq!(mood, Mood::Alert);
    assert!(visible > 0.3 && visible < 0.9, "{visible}");
}

#[test]
fn an_open_noise_carries_as_far_as_physics_says() {
    // 50 dB à 1 m, seuil 30 dB : entendu à 9,5 m, pas à 10,5 m.
    for (distance, heard) in [(9.5, true), (10.5, false)] {
        let mut e = engine();
        let g = guard(&mut e, Senses::default());
        run(&mut e, 1);
        // Mesuré depuis les oreilles, à 1,61 m.
        noise(&mut e, Vec3::new(0.0, 1.41, distance), 50.0);
        run(&mut e, 1);
        assert_eq!(mind(&e, g).mood == Mood::Curious, heard, "{distance} m");
    }
    let keen = Senses {
        hearing: Hearing {
            acuity: 10.0,
            ..Hearing::default()
        },
        ..Senses::default()
    };
    let mut e = engine();
    let g = guard(&mut e, keen);
    run(&mut e, 1);
    noise(&mut e, Vec3::new(0.0, 0.0, 25.0), 50.0);
    run(&mut e, 1);
    let m = mind(&e, g);
    assert_eq!(m.mood, Mood::Curious);
    assert_eq!(m.percepts[0].by, PerceivedBy::Hearing);
    let error = m.percepts[0].position.distance(Vec3::new(0.0, 0.0, 25.0));
    assert!(
        (error - 2.5).abs() < 0.1,
        "position approximative : {error}"
    );
}

#[test]
fn walls_muffle_and_an_open_door_lets_sound_around() {
    let level = |door: bool, occluder: Option<AudioOccluder>| {
        let mut e = engine();
        wall(
            &mut e,
            Vec3::new(0.0, -0.5, 0.0),
            Vec3::new(30.0, 0.5, 30.0),
        );
        // Plafond : sans lui, le son passe par-dessus la cloison.
        wall(&mut e, Vec3::new(0.0, 3.5, 0.0), Vec3::new(30.0, 0.5, 30.0));
        let g = guard(&mut e, Senses::default());
        // Cloison infranchissable, ou percée d'une ouverture de 2 m à 5 m de là.
        let parts: &[(f32, f32)] = if door {
            &[(-12.5, 16.5), (18.0, 12.0)]
        } else {
            &[(0.0, 30.0)]
        };
        for (x, half) in parts {
            let w = wall(&mut e, Vec3::new(*x, 1.5, -3.0), Vec3::new(*half, 1.5, 0.1));
            if let Some(o) = occluder.clone() {
                e.world.entity_mut(w).insert(o);
            }
        }
        run(&mut e, 1);
        let config = NavConfig {
            min: [-28.0; 2],
            max: [28.0; 2],
            ..NavConfig::default()
        };
        build_nav_world(&mut e.world, config, CrowdSettings::default()).unwrap();
        let body = se_senses::Body::of(&e.world, g).unwrap();
        let sound = Noise {
            position: Vec3::new(0.0, 0.0, -6.0),
            loudness: 60.0,
            kind: "test".into(),
            source: None,
            flat: false,
        };
        let acoustics = se_audio::collect_acoustics(&e.world).0;
        se_senses::hear(&e.world, &acoustics, g, body.eye(None), &sound, None, 0.0)
    };
    let shut = level(false, None);
    let straight = level_at(60.0, shut.distance);
    let loss = straight - shut.level;
    assert!((loss - se_senses::WALL_LOSS_DB).abs() < 0.1, "{shut:?}");
    assert_eq!(shut.detour, None);
    let open = level(true, None);
    let length = open.detour.unwrap();
    assert!(length > 9.0 && length < 14.0, "{length}");
    assert!(
        open.level > shut.level + 15.0 && open.level < straight,
        "{straight} {open:?} {shut:?}"
    );
    // Un rideau réglé dans l'audio étouffe moins qu'une cloison.
    let curtain: AudioOccluder = serde_json::from_value(serde_json::json!({
        "size": [60.0, 3.0, 0.2], "absorption": 0.5
    }))
    .unwrap();
    let soft = level(false, Some(curtain));
    assert!((straight - soft.level - 6.02).abs() < 0.05, "{soft:?}");
}

#[test]
fn players_make_steps_and_running_is_heard_farther() {
    let hears = |speed: f32, distance: f32| {
        let mut e = engine();
        let g = guard(&mut e, Senses::default());
        // Dans le dos du garde, de gauche à droite.
        let p = player(&mut e, Vec3::new(-2.0, 0.0, distance));
        for _ in 0..40 {
            let mut t = e.world.get_mut::<Transform3d>(p).unwrap();
            t.translation.x += speed * 0.05;
            run(&mut e, 1);
        }
        mind(&e, g).mood == Mood::Curious
    };
    assert!(hears(1.4, 8.0));
    assert!(!hears(1.4, 14.0));
    assert!(hears(5.0, 14.0));
    assert!(!hears(0.5, 6.0), "à pas de loup");
    assert!(!hears(30.0, 10.0), "un véhicule ne marche pas");
}

#[test]
fn a_thrown_bottle_and_a_starting_radio_are_heard() {
    let mut e = engine();
    wall(
        &mut e,
        Vec3::new(0.0, -0.5, 0.0),
        Vec3::new(30.0, 0.5, 30.0),
    );
    let g = guard(&mut e, Senses::default());
    e.world.spawn((
        at(Vec3::new(3.0, 3.0, 6.0)),
        Collider3d::new(ColliderShape3d::Sphere { radius: 0.1 }),
        RigidBody3d::new(BodyKind::Dynamic),
        NoiseMaker {
            impact: 75.0,
            ..NoiseMaker::default()
        },
    ));
    run(&mut e, 40);
    let m = mind(&e, g);
    assert_eq!(m.mood, Mood::Curious);
    assert_eq!(m.percepts[0].kind, "impact");

    let mut e = engine();
    let g = guard(&mut e, Senses::default());
    let radio = AudioEmitter {
        playing: false,
        ..AudioEmitter::new("audio/radio.ogg")
    };
    let r = e.world.spawn((at(Vec3::new(0.0, 0.0, 8.0)), radio)).id();
    run(&mut e, 5);
    assert_eq!(mind(&e, g).mood, Mood::Calm);
    e.world.get_mut::<AudioEmitter>(r).unwrap().playing = true;
    run(&mut e, 1);
    let m = mind(&e, g);
    assert_eq!(
        (m.mood, m.percepts[0].kind.as_str()),
        (Mood::Curious, "sound")
    );
}

#[test]
fn a_guard_hears_a_window_break_behind_him() {
    use se_audio::contact::{BodySpec, Broken, Burst, Outline, Support, WorldSounds};
    let mut e = engine();
    let g = guard(&mut e, Senses::default());
    let pane = e
        .world
        .spawn((at(Vec3::new(0.0, 0.0, 12.0)), EntityId(77)))
        .id();
    run(&mut e, 2);
    let glass = |size: Vec3, mass| BodySpec {
        material: "glass".into(),
        outline: Outline::Box(size),
        mass,
        wall: None,
        support: Support::Free,
        fill: 0.0,
    };
    e.world.resource_mut::<WorldSounds>().break_apart(Broken {
        entity: pane,
        position: Vec3::new(0.0, 1.0, 12.0),
        shard: glass(Vec3::new(0.1, 0.1, 0.004), Some(0.1)),
        whole: glass(Vec3::new(1.0, 1.0, 0.004), None),
        burst: Burst {
            pieces: 40,
            energy: 6.0,
        },
    });
    run(&mut e, 2);
    let m = mind(&e, g);
    assert_eq!(m.mood, Mood::Curious);
    assert_eq!(m.percepts[0].kind, "break");
}

#[test]
fn a_still_sentry_forgets_after_its_memory() {
    let mut e = engine();
    let g = guard(
        &mut e,
        Senses {
            memory_seconds: 4.0,
            ..Senses::default()
        },
    );
    let p = player(&mut e, Vec3::new(0.0, 0.0, -8.0));
    run(&mut e, 40);
    assert_eq!(mind(&e, g).mood, Mood::Alert);
    // Le joueur disparaît (téléporté) : perdu, cherché, oublié.
    e.world.get_mut::<Transform3d>(p).unwrap().translation = Vec3::new(200.0, 0.0, 0.0);
    run(&mut e, 20);
    let m = mind(&e, g);
    assert_eq!(m.mood, Mood::Searching);
    assert!(m.certainty > 0.5 && m.certainty < 1.0);
    assert!(m.place("@search", None).is_some());
    run(&mut e, 300);
    let m = mind(&e, g);
    assert_eq!((m.mood, m.percepts.len(), m.search), (Mood::Calm, 0, None));
    assert_eq!(
        events(&e),
        [SenseEvent::See, SenseEvent::Lose, SenseEvent::GiveUp]
    );
    // Entité supprimée pendant la poursuite : rien ne casse.
    e.world.get_mut::<Transform3d>(p).unwrap().translation = Vec3::new(0.0, 0.0, -8.0);
    run(&mut e, 40);
    assert_eq!(mind(&e, g).mood, Mood::Alert);
    e.world.despawn(p);
    run(&mut e, 20);
    assert_eq!(mind(&e, g).mood, Mood::Searching);
}

#[test]
fn it_works_in_2d_too() {
    let mut e = engine();
    let g = e
        .world
        .spawn((Transform::from_xy(0.0, 0.0), Senses::default()))
        .id();
    e.world
        .spawn((Transform::from_xy(8.0, 0.0), Player::default()));
    run(&mut e, 40);
    assert_eq!(mind(&e, g).mood, Mood::Alert);
    e.world
        .spawn((Transform::from_xy(4.0, 0.0), Collider::cuboid(0.2, 3.0)));
    run(&mut e, 20);
    assert_eq!(
        mind(&e, g).mood,
        Mood::Searching,
        "un mur vient de se dresser"
    );
    // Un garde qui marche regarde devant lui.
    let mut e2 = engine();
    let g = e2
        .world
        .spawn((Transform::from_xy(0.0, 0.0), Senses::default()))
        .id();
    e2.world
        .spawn((Transform::from_xy(-8.0, 0.0), Player::default()));
    for _ in 0..40 {
        e2.world.get_mut::<Transform>(g).unwrap().translation += Vec2::new(0.07, 0.0);
        run(&mut e2, 1);
    }
    assert_eq!(mind(&e2, g).mood, Mood::Calm);
}

#[test]
fn a_recorded_game_replays_the_same_senses() {
    let mut e = engine();
    guard(&mut e, Senses::default());
    let p = player(&mut e, Vec3::new(4.0, 0.0, 6.0));
    run(&mut e, 7);
    let id = *e.world.get::<EntityId>(p).unwrap();
    e.start_recording(1000, 1).unwrap();
    // Le monde a été reposé à neuf : mêmes identifiants, autres entités.
    let p = se_ecs::find_entity(&mut e.world, id).unwrap();
    for tick in 0..120 {
        let mut t = e.world.get_mut::<Transform3d>(p).unwrap();
        t.translation.x -= 0.07;
        if tick == 60 {
            // Bruit venu de l'extérieur (outil, réseau).
            noise(&mut e, Vec3::new(-6.0, 0.0, -3.0), 80.0);
        }
        e.run_ticks(1);
    }
    let session = e.stop_recording().unwrap();
    assert!(session.to_json().unwrap().contains("\"noises\""));
    let session = Session::from_json(&session.to_json().unwrap(), "test").unwrap();
    let report = e
        .replay_session(&session, ReplayOptions::default())
        .unwrap();
    assert!(report.divergence.is_none(), "{:?}", report.divergence);
}

#[test]
fn unknown_detects_are_reported() {
    let mut e = engine();
    guard(
        &mut e,
        Senses {
            detects: vec!["Dragon".into()],
            ..Senses::default()
        },
    );
    run(&mut e, 1);
    let stats = e.world.resource::<se_senses::SensesStats>();
    assert_eq!(stats.unknown_detects, ["Dragon"]);
}

/// Mille gardes, cent joueurs qui courent, une ville de 400 murs. En release :
/// Un poste de radio posé sur son bus, ou sur celui du projet, s'entend ; la musique du jeu non.
#[test]
fn guards_hear_the_world_not_the_soundtrack() {
    for (bus, heard) in [("radio", true), ("machines", true), ("music", false)] {
        let mut e = engine();
        let g = guard(&mut e, Senses::default());
        let radio = AudioEmitter {
            bus: bus.into(),
            playing: false,
            ..AudioEmitter::new("audio/radio.ogg")
        };
        let r = e.world.spawn((at(Vec3::new(0.0, 0.0, 6.0)), radio)).id();
        run(&mut e, 2);
        e.world.get_mut::<AudioEmitter>(r).unwrap().playing = true;
        run(&mut e, 3);
        assert_eq!(mind(&e, g).mood == Mood::Curious, heard, "{bus}");
    }
}

/// `cargo test --release -p se_senses -- --ignored --nocapture`.
#[test]
#[ignore = "mesure, à lancer seule en release"]
fn a_thousand_guards_fit_in_a_tick() {
    let mut e = engine();
    for i in 0..400_u16 {
        let (x, z) = (f32::from(i % 20), f32::from(i / 20));
        wall(
            &mut e,
            Vec3::new(x * 20.0 - 190.0, 1.5, z * 20.0 - 190.0),
            Vec3::new(4.0, 1.5, 0.2),
        );
    }
    for i in 0..1000_u16 {
        let (x, z) = (f32::from(i % 40), f32::from(i / 40));
        let p = Vec3::new(x * 10.0 - 195.0, 0.0, z * 16.0 - 193.0);
        e.world.spawn((at(p), Senses::default()));
    }
    let players: Vec<Entity> = (0..100_u16)
        .map(|i| {
            let (x, z) = (f32::from(i % 10), f32::from(i / 10));
            player(&mut e, Vec3::new(x * 40.0 - 180.0, 0.0, z * 40.0 - 185.0))
        })
        .collect();
    run(&mut e, 5);
    let start = std::time::Instant::now();
    for _ in 0..200 {
        for p in &players {
            e.world.get_mut::<Transform3d>(*p).unwrap().translation.x += 0.2;
        }
        se_senses::senses_step(&mut e.world);
    }
    let ms = start.elapsed().as_secs_f64() * 1000.0 / 200.0;
    println!(
        "{ms:.2} ms par tick, {:?}",
        e.world.resource::<se_senses::SensesStats>()
    );
    assert!(ms < 5.0, "{ms} ms");
}

#[test]
fn animated_steps_replace_the_computed_ones() {
    let mut e = engine();
    let g = guard(&mut e, Senses::default());
    let p = player(&mut e, Vec3::new(0.0, 0.0, 5.0));
    run(&mut e, 1);
    let id = *e.world.get::<EntityId>(p).unwrap();
    for tick in 0..60 {
        e.world.get_mut::<Transform3d>(p).unwrap().translation.x += 0.07;
        // Un pied posé toutes les demi-secondes, comme le dépose `se_anim`.
        if tick % 10 == 0 {
            e.world.resource_mut::<Noises>().push(Noise {
                position: Vec3::new(0.0, 0.0, 5.2),
                loudness: 0.0,
                kind: "step".into(),
                source: Some(id),
                flat: false,
            });
        }
        run(&mut e, 1);
    }
    let noises = e.world.resource::<Noises>();
    let steps: Vec<&Noise> = noises.recent().collect();
    assert_eq!(steps.len(), 6, "{steps:?}");
    assert!(steps.iter().all(|n| (n.loudness - 50.0).abs() < 1.0));
    assert!(steps.iter().all(|n| (n.position.z - 5.2).abs() < 1e-6));
    assert_eq!(mind(&e, g).mood, Mood::Curious);
}

/// Terrain de la phase 114 : on ne voit pas à travers une colline, mais bien sur un sol plat.
#[test]
fn a_hill_hides_and_flat_ground_does_not() {
    for (height, seen) in [(0.0_f32, true), (4.0, false)] {
        let mut e = engine();
        let ground = e.world.spawn(at(Vec3::ZERO)).id();
        let n = 41_usize;
        // Crête en travers, à mi-chemin (z = −10).
        let heights = (0..n * n)
            .map(|i| {
                let z = (i / n) as f32 - 20.0;
                (height * (1.0 - (z + 10.0).abs() / 4.0)).max(0.0)
            })
            .collect();
        let hill = StaticCollider3d::new(
            StaticShape3d::Heightfield {
                heights,
                columns: n,
                rows: n,
                size: [40.0, 40.0],
                holes: Vec::new(),
            },
            Vec3::ZERO,
            CollisionLayer::Terrain,
        );
        e.world
            .resource_mut::<Physics3d>()
            .insert_static(ground, 0, &hill)
            .unwrap();
        let g = guard(&mut e, Senses::default());
        player(&mut e, Vec3::new(0.0, 0.0, -18.0));
        run(&mut e, 40);
        assert_eq!(
            events(&e).contains(&SenseEvent::See),
            seen,
            "crête {height} m"
        );
        if seen {
            assert_eq!(mind(&e, g).mood, Mood::Alert);
        }
    }
}

/// Phase 130 : une caisse qui tombe s'entend sans aucun réglage, et la matière compte.
#[test]
fn a_guard_hears_a_crate_fall_on_metal_without_any_setting() {
    let level = |floor: &str| {
        let mut e = engine();
        let real = |id: &str| se_ecs::RealMaterial {
            material: id.to_owned(),
            finish: "raw".to_owned(),
            wet: false,
        };
        let ground = wall(
            &mut e,
            Vec3::new(0.0, -0.05, 0.0),
            Vec3::new(20.0, 0.05, 20.0),
        );
        e.world.entity_mut(ground).insert(real(floor));
        // Dans son dos : il ne la voit pas.
        let who = guard(&mut e, Senses::default());
        let shape = ColliderShape3d::Box {
            half_extents: Vec3::splat(0.25),
        };
        e.world.spawn((
            at(Vec3::new(0.0, 1.5, 8.0)),
            Collider3d {
                density: 130.0,
                ..Collider3d::new(shape)
            },
            RigidBody3d::new(BodyKind::Dynamic),
            real("oak"),
        ));
        run(&mut e, 40);
        let heard = mind(&e, who);
        assert!(
            events(&e).contains(&SenseEvent::Hear),
            "sur {floor} : {heard:?}"
        );
        e.world
            .resource::<se_command::Noises>()
            .recent()
            .map(|n| n.loudness)
            .fold(0.0, f32::max)
    };
    assert!(level("steel") > level("rubber_floor") + 3.0);
}
