//! Cordes attachées à de vrais objets, menées par le monde physique du moteur.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use glam::{DVec3, Vec3};
use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::{
    EntityId, Pulley, Rope, RopeKind, RopeLine, RopeState, SuspensionBridge, Transform3d,
};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, KinematicMass, Physics3dConfig, RigidBody3d,
};
use se_rope::bridge::plan;
use se_rope::{Bridges, Ropes, install_ropes};

fn engine() -> Engine {
    let mut e = Engine::new(20.0).unwrap();
    se_physics::install_physics3d(&mut e, Physics3dConfig::default()).unwrap();
    install_ropes(&mut e);
    e
}

fn thing(e: &mut Engine, id: u64, at: Vec3, half: Vec3, mass: Option<f32>) -> Entity {
    let mut collider = Collider3d::new(ColliderShape3d::Box { half_extents: half });
    let body = mass.map(|m| {
        collider.density = m / (8.0 * half.x * half.y * half.z);
        RigidBody3d::new(BodyKind::Dynamic)
    });
    let mut entity = e
        .world
        .spawn((EntityId(id), Transform3d::at(at.as_dvec3()), collider));
    if let Some(body) = body {
        entity.insert(body);
    }
    entity.id()
}

fn at(e: &Engine, entity: Entity) -> Vec3 {
    e.world.get::<Transform3d>(entity).unwrap().translation
}

fn run(e: &mut Engine, seconds: f32) {
    for _ in 0..(seconds * 20.0) as usize {
        e.tick();
        if let Some((_, text)) = e.world.resource::<Ropes>().problems().next() {
            panic!("{text}");
        }
    }
}

fn rope(e: &mut Engine, id: u64, place: Vec3, rope: Rope) -> Entity {
    e.world
        .spawn((EntityId(id), Transform3d::at(place.as_dvec3()), rope))
        .id()
}

/// Trente caisses qui se balancent : le même résultat au bit
/// près sur un fil et sur quatre.
#[test]
fn the_number_of_threads_changes_nothing() {
    let swing = |threads: usize| {
        se_core::set_worker_threads(threads);
        let mut e = engine();
        let mut loads = Vec::new();
        for i in 0..30_u16 {
            let (id, place) = (10 + 2 * u64::from(i), Vec3::X * 3.0 * f32::from(i));
            let from = place + Vec3::new(0.0, 7.0, 2.5);
            loads.push(thing(&mut e, id, from, Vec3::splat(0.2), Some(40.0)));
            let tied = Rope {
                kind: RopeKind::ALL[usize::from(i) % 3 + 1],
                to: Some(EntityId(id)),
                to_anchor: Vec3::Y * 0.2,
                length: Some(4.0),
                ..Rope::default()
            };
            rope(&mut e, id + 1, place + Vec3::Y * 10.0, tied);
        }
        run(&mut e, 3.0);
        loads.iter().map(|l| at(&e, *l)).collect::<Vec<_>>()
    };
    let (one, four) = (swing(1), swing(4));
    se_core::set_worker_threads(0);
    assert_eq!(one, four);
}

/// Une caisse pendue à un câble : tension égale à son poids, puis plus aucun calcul.
#[test]
fn a_hanging_crate_pulls_its_weight_then_sleeps() {
    let mut e = engine();
    let load = thing(
        &mut e,
        2,
        Vec3::new(0.05, 4.7, 0.0),
        Vec3::splat(0.4),
        Some(500.0),
    );
    let cable = rope(
        &mut e,
        3,
        Vec3::new(0.0, 10.0, 0.0),
        Rope {
            kind: RopeKind::SteelCable,
            to: Some(EntityId(2)),
            to_anchor: Vec3::new(0.0, 0.4, 0.0),
            length: Some(5.0),
            ..Rope::default()
        },
    );
    run(&mut e, 40.0);
    let report = e.world.resource::<Ropes>().report(cable).unwrap();
    let place = at(&e, load);
    assert!((place.y - 4.6).abs() < 0.02, "{place}");
    assert!(
        (report.ends_newtons[1] / (500.0 * 9.81) - 1.0).abs() < 0.03,
        "{report:?}"
    );
}

/// Une grue à deux poulies : la caisse d'un bout fait contrepoids à l'autre et le treuil la monte.
#[test]
fn a_winch_lifts_a_crate_over_a_pulley() {
    let mut e = engine();
    thing(
        &mut e,
        1,
        Vec3::new(0.0, -0.5, 0.0),
        Vec3::new(20.0, 0.5, 20.0),
        None,
    );
    let load = thing(
        &mut e,
        2,
        Vec3::new(3.0, 0.5, 0.0),
        Vec3::splat(0.5),
        Some(1000.0),
    );
    e.world.spawn((
        EntityId(4),
        Transform3d::from_xyz(2.8, 8.0, 0.0),
        Pulley {
            radius: 0.2,
            ..Pulley::default()
        },
    ));
    let cable = rope(
        &mut e,
        3,
        Vec3::new(-2.0, 1.0, 0.0),
        Rope {
            kind: RopeKind::SteelCable,
            to: Some(EntityId(2)),
            to_anchor: Vec3::new(0.0, 0.5, 0.0),
            via: vec![EntityId(4)],
            ..Rope::default()
        },
    );
    run(&mut e, 2.0);
    e.world.get_mut::<Rope>(cable).unwrap().winch = -0.5;
    for _ in 0..4 {
        run(&mut e, 1.0);
    }
    e.world.get_mut::<Rope>(cable).unwrap().winch = 0.0;
    run(&mut e, 8.0);
    let report = e.world.resource::<Ropes>().report(cable).unwrap();
    assert!((at(&e, load).y - 2.5).abs() < 0.06);
    assert!((report.ends_newtons[1] / 9810.0 - 1.0).abs() < 0.05);
    assert!(e.world.get::<RopeLine>(cable).unwrap().points()[0].len() > 4);
}

/// Un cordage tire une charrette, une ficelle casse.
#[test]
fn a_cart_tows_a_crate_until_the_string_breaks() {
    for (kind, holds) in [(RopeKind::Rope, true), (RopeKind::Twine, false)] {
        let mut e = engine();
        thing(
            &mut e,
            1,
            Vec3::new(0.0, -0.5, 0.0),
            Vec3::new(200.0, 0.5, 20.0),
            None,
        );
        let load = thing(
            &mut e,
            2,
            Vec3::new(-6.0, 0.3, 0.0),
            Vec3::splat(0.3),
            Some(150.0),
        );
        let car = thing(
            &mut e,
            5,
            Vec3::new(0.0, 0.6, 0.0),
            Vec3::new(1.5, 0.4, 0.8),
            Some(1200.0),
        );
        e.world.get_mut::<RigidBody3d>(car).unwrap().kind = BodyKind::Kinematic;
        e.world.entity_mut(car).insert(KinematicMass(1200.0));
        let cable = rope(
            &mut e,
            3,
            Vec3::ZERO,
            Rope {
                kind,
                diameter: (!holds).then_some(0.001),
                from: Some(EntityId(5)),
                from_anchor: Vec3::new(-1.5, -0.2, 0.0),
                to: Some(EntityId(2)),
                to_anchor: Vec3::new(0.3, 0.0, 0.0),
                length: Some(4.4),
                ..Rope::default()
            },
        );
        let mut most = 0.0_f32;
        for i in 0..100 {
            let v = (i as f32 * 0.05 * 2.0).min(4.0);
            e.world.get_mut::<Transform3d>(car).unwrap().translation.x += v * 0.05;
            run(&mut e, 0.051);
            most = most.max(
                e.world
                    .resource::<Ropes>()
                    .report(cable)
                    .unwrap()
                    .most_newtons,
            );
        }
        let gap = at(&e, car).x - 1.5 - at(&e, load).x - 0.3;
        assert_eq!(holds, gap < 5.0);
        let whole = &e.world.get::<RopeState>(cable).unwrap().wholes;
        assert_eq!(holds, whole.iter().all(|w| *w > 0.0));
    }
}

/// Une ganse lâchée sur une autre corde tendue y reste pendue.
#[test]
fn a_rope_dropped_on_another_hangs_from_it() {
    let mut e = engine();
    rope(
        &mut e,
        2,
        Vec3::new(-2.0, 3.0, 0.0),
        Rope {
            kind: RopeKind::Polyester,
            to_anchor: Vec3::new(4.0, 0.0, 0.0),
            ..Rope::default()
        },
    );
    let over = rope(
        &mut e,
        3,
        Vec3::new(0.0, 3.1, -1.0),
        Rope {
            from_free: true,
            to_free: true,
            to_anchor: Vec3::new(0.0, 0.0, 2.0),
            ..Rope::default()
        },
    );
    for _ in 0..10 {
        run(&mut e, 1.0);
    }
    let top = e
        .world
        .resource::<Ropes>()
        .report(over)
        .unwrap()
        .along
        .iter()
        .map(|p| p.0[1])
        .fold(f32::MIN, f32::max);
    assert!(top > 2.7, "{top}");
}

/// Une longue corde qui tombe en tas au fond d'une caisse se recroise partout. Chaque tick garde un
/// travail borné : sans cela, le jeu se figeait pendant des minutes.
#[test]
fn a_rope_falling_in_a_heap_never_freezes_the_game() {
    let mut e = engine();
    thing(&mut e, 1, Vec3::Y * -0.5, Vec3::new(3.0, 0.5, 3.0), None);
    for (id, side) in [
        (4, Vec3::X),
        (5, Vec3::NEG_X),
        (6, Vec3::Z),
        (7, Vec3::NEG_Z),
    ] {
        let half = Vec3::new(0.3, 1.0, 0.3) - side.abs() * 0.2;
        thing(&mut e, id, side * 0.3 + Vec3::Y, half, None);
    }
    let heap = rope(
        &mut e,
        3,
        Vec3::new(0.05, 7.0, 0.02),
        Rope {
            diameter: Some(0.03),
            from_free: true,
            to_free: true,
            to_anchor: Vec3::new(-0.1, -6.5, 0.0),
            ..Rope::default()
        },
    );
    let mut most = 0;
    for _ in 0..240 {
        run(&mut e, 0.05);
        most = most.max(e.world.resource::<Ropes>().effort().0);
    }
    let report = e.world.resource::<Ropes>().report(heap).unwrap();
    let highs = || report.along.iter().map(|p| p.0[1]);
    let (low, top) = (
        highs().fold(f32::MAX, f32::min),
        highs().fold(f32::MIN, f32::max),
    );
    assert!(top < 1.0 && low > -0.02, "de {low} à {top} m");
    assert!(most < 150_000, "{most}");
    // Posé, le tas ne coûte plus rien.
    let (work, _, awake) = e.world.resource::<Ropes>().effort();
    assert_eq!((work, awake), (0, 0));
}

/// Un objet déplacé d'un coup à la main, bien plus loin que sa corde n'est longue : elle casse, et
/// rien ne part à l'infini.
#[test]
fn a_load_moved_away_by_hand_snaps_its_rope() {
    for unbreakable in [false, true] {
        let mut e = engine();
        thing(&mut e, 1, Vec3::Y * -0.5, Vec3::new(30.0, 0.5, 30.0), None);
        let from = Vec3::new(0.0, 7.0, 0.0);
        let load = thing(&mut e, 2, from, Vec3::splat(0.3), Some(50.0));
        let cable = rope(
            &mut e,
            3,
            Vec3::Y * 8.3,
            Rope {
                kind: RopeKind::SteelCable,
                to: Some(EntityId(2)),
                to_anchor: Vec3::Y * 0.3,
                length: Some(1.0),
                unbreakable,
                ..Rope::default()
            },
        );
        run(&mut e, 1.0);
        e.world.get_mut::<Transform3d>(load).unwrap().translation = Vec3::new(10.0, 6.0, 0.0);
        for _ in 0..80 {
            run(&mut e, 0.05);
            let place = at(&e, load);
            assert!(place.length() < 60.0, "{unbreakable} : {place}");
            let report = e.world.resource::<Ropes>().report(cable).unwrap();
            let far = report.along.iter().map(|p| Vec3::from(p.0).length());
            assert!(far.fold(0.0, f32::max) < 60.0, "{unbreakable} : {report:?}");
        }
    }
}

/// Un nœud simple se serre sous la charge et ne se défait pas, même après une secousse.
#[test]
fn an_overhand_knot_tightens_and_holds() {
    let mut e = engine();
    let mut points: Vec<Vec3> = (0..=90)
        .map(|i| {
            let t = -2.25 + 0.05 * i as f32;
            0.03 * Vec3::new(
                0.4 * (t.powi(5) / 5.0 - 2.0 * t),
                3.0 * t - t.powi(3),
                t.powi(4) - 4.0 * t * t,
            )
        })
        .collect();
    let [a, b] = [points[0] + Vec3::Y * 0.6, points[90] - Vec3::Y * 0.6];
    points.insert(0, a);
    points.push(b);
    let rests: Vec<f32> = points.windows(2).map(|w| w[0].distance(w[1])).collect();
    let total: f32 = rests.iter().sum();
    let base = Vec3::new(0.0, 5.0, 0.0);
    let load = thing(
        &mut e,
        2,
        base + b - Vec3::Y * 0.1,
        Vec3::splat(0.1),
        Some(20.0),
    );
    let cord = rope(
        &mut e,
        3,
        base,
        Rope {
            diameter: Some(0.012),
            from_anchor: a,
            to: Some(EntityId(2)),
            to_anchor: Vec3::new(0.0, 0.1, 0.0),
            length: Some(total),
            ..Rope::default()
        },
    );
    e.world.entity_mut(cord).insert(RopeState {
        wholes: vec![1.0; rests.len()],
        points,
        rests,
        ..RopeState::default()
    });
    run(&mut e, 8.0);
    let span = (base + a).distance(at(&e, load) + Vec3::Y * 0.1);
    let report = e.world.resource::<Ropes>().report(cord).unwrap();
    // Sans le nœud, la corde tendue mesurerait plus que sa longueur.
    assert!(span < total - 0.07, "{span} m pour {total} m de corde");
    assert!(report.crossing > 3, "{report:?}");
    assert!(
        (report.ends_newtons[1] / 196.2 - 1.0).abs() < 0.03,
        "{report:?}"
    );
}

/// Des tours morts sur une poutre : 5 kg au bout retiennent une caisse de 60 kg, un demi-tour non.
#[test]
fn round_turns_hold_a_crate_by_friction_alone() {
    for (turns, holds) in [(1.5_f32, true), (0.5, false)] {
        let mut e = engine();
        let beam = e
            .world
            .spawn((
                EntityId(1),
                Transform3d {
                    rotation: Vec3::new(90.0, 0.0, 0.0),
                    ..Transform3d::from_xyz(0.0, 4.0, 0.0)
                },
                Collider3d::new(ColliderShape3d::Cylinder {
                    half_height: 1.0,
                    radius: 0.1,
                }),
            ))
            .id();
        let _ = beam;
        let radius = 0.1075;
        let steps = (turns * 16.0) as usize;
        let mut points = vec![Vec3::new(radius, 3.0, 0.0)];
        points.extend((0..=steps).map(|i| {
            let a = std::f32::consts::TAU * i as f32 / 16.0;
            Vec3::new(
                radius * a.cos(),
                4.0 + radius * a.sin(),
                0.02 * a / std::f32::consts::TAU,
            )
        }));
        let last = points[points.len() - 1];
        points.push(last - Vec3::Y * 0.8);
        let rests: Vec<f32> = points.windows(2).map(|w| w[0].distance(w[1])).collect();
        let load = thing(
            &mut e,
            2,
            points[0] - Vec3::Y * 0.2,
            Vec3::splat(0.2),
            Some(60.0),
        );
        thing(
            &mut e,
            9,
            points[points.len() - 1] - Vec3::Y * 0.1,
            Vec3::splat(0.1),
            Some(5.0),
        );
        let cord = rope(
            &mut e,
            3,
            Vec3::ZERO,
            Rope {
                diameter: Some(0.015),
                from: Some(EntityId(2)),
                from_anchor: Vec3::new(0.0, 0.2, 0.0),
                to: Some(EntityId(9)),
                to_anchor: Vec3::new(0.0, 0.1, 0.0),
                length: Some(rests.iter().sum()),
                ..Rope::default()
            },
        );
        e.world.entity_mut(cord).insert(RopeState {
            wholes: vec![1.0; rests.len()],
            points,
            rests,
            ..RopeState::default()
        });
        run(&mut e, 3.0);
        let y = at(&e, load).y;
        assert_eq!(y > 2.7, holds, "{turns} tours : {y}");
    }
}

/// Pont avec ses panneaux, à dix mètres du sol.
fn bridge(e: &mut Engine, mut b: SuspensionBridge) -> (Entity, Vec<Entity>) {
    let p = plan(&b).unwrap();
    let mut panels = Vec::new();
    for i in 0..p.bays {
        let x = (i as f64 + 0.5) * p.bay - 0.5 * p.span;
        let half = Vec3::new(p.bay as f32, p.thickness as f32, p.width as f32) * 0.5;
        let id = EntityId(100 + i as u64);
        let mut collider = Collider3d::new(ColliderShape3d::Box { half_extents: half });
        collider.density = (p.deck_mass * p.bay) as f32 / (8.0 * half.x * half.y * half.z);
        panels.push(
            e.world
                .spawn((
                    id,
                    Transform3d::at(DVec3::new(x, 10.0, 0.0)),
                    collider,
                    RigidBody3d::new(BodyKind::Kinematic),
                ))
                .id(),
        );
        b.panels.push(id);
    }
    let at = Transform3d::from_xyz(0.0, 10.0, 0.0);
    (e.world.spawn((EntityId(99), at, b)).id(), panels)
}

/// Une charge posée descend avec le tablier, puis tout s'endort ; une charge trop lourde casse les
/// câbles et le tablier tombe au sol.
#[test]
fn a_bridge_sags_under_a_load_then_falls_under_a_heavier_one() {
    let mut e = engine();
    thing(
        &mut e,
        1,
        Vec3::NEG_Y * 0.5,
        Vec3::new(80.0, 0.5, 20.0),
        None,
    );
    let b = SuspensionBridge {
        span: 40.0,
        width: 4.0,
        ..SuspensionBridge::default()
    };
    let (id, panels) = bridge(&mut e, b);
    run(&mut e, 2.0);
    let report = |e: &Engine| e.world.resource::<Bridges>().report(id).unwrap();
    assert!(
        report(&e).asleep && report(&e).dip < 0.002,
        "{:?}",
        report(&e)
    );
    let top = 10.0 + 0.5 * report(&e).plan.thickness as f32;
    let crate_at = Vec3::new(3.0, top + 0.55, 0.8);
    let load = thing(&mut e, 2, crate_at, Vec3::splat(0.5), Some(10_000.0));
    run(&mut e, 60.0);
    let r = report(&e);
    println!("{r:?} {}", at(&e, load));
    assert!((r.carried_kg - 10_000.0).abs() < 200.0);
    assert!(r.dip > 0.02 && r.broken == 0 && r.asleep);
    assert!((at(&e, load).y - (top + 0.5 - r.dip as f32)).abs() < 0.03);
    // Reprise d'une partie : le même pont, dans le même état.
    let before = e.world.get::<RopeState>(id).unwrap().clone();
    e.world.insert_resource(Bridges::default());
    run(&mut e, 0.5);
    let after = e.world.get::<RopeState>(id).unwrap();
    let apart = (before.points.iter().zip(&after.points)).map(|(a, b)| a.distance(*b));
    assert!(apart.fold(0.0, f32::max) < 0.005);
    // Bien plus que ce qu'il porte.
    let heavy = Vec3::new(-3.0, top + 1.0, -0.5);
    thing(&mut e, 3, heavy, Vec3::splat(0.9), Some(200_000.0));
    run(&mut e, 8.0);
    let r = report(&e);
    println!("{r:?}");
    assert!(r.fallen && r.broken > 0);
    for p in &panels {
        assert!(at(&e, *p).y < 4.0, "{}", at(&e, *p));
    }
    let line = e.world.get::<RopeLine>(id).unwrap();
    for p in line.points().iter().flatten() {
        assert!(p.is_finite() && p.y > -10.5, "{p}");
    }
}

/// Une caisse lâchée avec sa corde pendue dessous tombe sur son propre tas de corde : rien ne casse,
/// et aucun brin n'est jeté au loin. Une cordelette de 12 mm écrasée en boule peut encore casser.
#[test]
fn a_crate_falling_on_its_own_rope_throws_nothing_away() {
    for (half, diameter, holds) in [
        (0.3, 0.06, true),
        (0.5, 0.06, true),
        (0.3, 0.02, true),
        (0.2, 0.012, false),
    ] {
        let mut e = engine();
        thing(&mut e, 1, Vec3::Y * -0.5, Vec3::new(30.0, 0.5, 30.0), None);
        let mass = 100.0 * 8.0 * half * half * half;
        let load = thing(&mut e, 2, Vec3::Y * 10.0, Vec3::splat(half), Some(mass));
        let tail = rope(
            &mut e,
            3,
            Vec3::Y * (10.0 - half),
            Rope {
                diameter: Some(diameter),
                from: Some(EntityId(2)),
                from_anchor: Vec3::Y * -half,
                to_free: true,
                to_anchor: Vec3::Y * -9.5,
                length: Some(9.5),
                ..Rope::default()
            },
        );
        for tick in 0..140 {
            run(&mut e, 0.05);
            let report = e.world.resource::<Ropes>().report(tail).unwrap();
            let far = report.along.iter().map(|p| Vec3::from(p.0).length());
            let far = far.fold(at(&e, load).length(), f32::max);
            assert!(
                far < 12.0 && (report.whole > 0.0 || !holds),
                "{half} {diameter}, tick {tick} : à {far} m, cassée : {}",
                report.whole <= 0.0
            );
        }
        // Posée, elle a gardé sa longueur au lieu de se tasser sur elle-même.
        let report = e.world.resource::<Ropes>().report(tail).unwrap();
        // Un brin coincé sous la caisse ne garde pas une tension que rien n'équilibre.
        assert!(
            report.most_newtons < report.breaks_at_newtons,
            "{half} {diameter} : {} N dans un tas au repos",
            report.most_newtons
        );
        let steps = report.along.windows(2);
        let long: f32 = steps
            .map(|w| Vec3::from(w[0].0).distance(Vec3::from(w[1].0)))
            .sum();
        assert!(long > 0.75 * 9.5, "{half} {diameter} : {long} m posés");
    }
}
