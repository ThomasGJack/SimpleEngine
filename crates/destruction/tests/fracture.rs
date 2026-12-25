//! Phase 204 : chaque matière casse à sa façon, se fissure avant de céder et s'use.
#![allow(clippy::unwrap_used)]

use glam::Vec3;
use se_command::EntityId;
use se_core::Engine;
use se_destruction::{
    Anchors, BreakReport, Breakable, Cut, DestructionSettings, Fissures, Grain, Impact, Rubble,
    RubbleShards, Ruins, install_physics_with_destruction, resistance_of,
};
use se_ecs::entity::Entity;
use se_ecs::{RealMaterial, Transform3d};
use se_physics::{BodyKind, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d};

fn engine() -> Engine {
    let mut e = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut e.registry).unwrap();
    se_destruction::register_destruction_components(&mut e.registry).unwrap();
    se_liquid::install_liquids(&mut e);
    install_physics_with_destruction(&mut e, Physics3dConfig::default());
    e.world.spawn(DestructionSettings {
        max_pieces: 1000,
        max_debris: 5000,
        ..DestructionSettings::default()
    });
    e
}

fn object(e: &mut Engine, size: Vec3, name: &str, breakable: Breakable) -> Entity {
    let library = se_matter::Library::builtin().unwrap();
    let density = library
        .physics(library.material(name).unwrap(), false)
        .density
        .value;
    e.world
        .spawn((
            EntityId(2),
            Transform3d::from_xyz(0.0, 2.0, 0.0),
            Collider3d {
                density: density as f32,
                ..Collider3d::new(ColliderShape3d::Box {
                    half_extents: 0.5 * size,
                })
            },
            RealMaterial {
                material: name.into(),
                finish: "raw".into(),
                wet: false,
            },
            breakable,
        ))
        .id()
}

fn edges() -> Breakable {
    Breakable {
        anchors: Anchors::Edges,
        ..Breakable::default()
    }
}

fn blow(mass: f32, speed: f32) -> Impact {
    Impact {
        point: Vec3::new(0.0, 2.0, 0.0),
        direction: Vec3::NEG_Z,
        speed,
        mass,
        radius: 0.02,
        young: 2.1e11,
    }
}

fn strike(e: &mut Engine, target: Entity, impact: Impact) -> Vec<BreakReport> {
    let before = e.world.resource::<Ruins>().history().count();
    e.world.resource_mut::<Ruins>().strike(target, None, impact);
    e.run_ticks(1);
    let ruins = e.world.resource::<Ruins>();
    ruins.history().skip(before).cloned().collect()
}

/// Morceaux dont le centre est dans le carré de 5 cm du milieu, et allongement moyen.
fn counted(e: &Engine, pane: Entity) -> (usize, f32) {
    let pattern = e.world.resource::<Ruins>().pattern(pane).unwrap();
    let inside: Vec<_> = pattern
        .shards
        .iter()
        .filter(|s| s.center.x.abs() < 0.025 && s.center.y.abs() < 0.025)
        .collect();
    let long = pattern.shards.iter().map(|s| {
        // Le plus grand écart de l'éclat, et sa largeur en travers.
        let points = s.shape.points();
        let spread = |d: Vec3| {
            let all = points.iter().map(|p| p.dot(d));
            let (lo, hi) = all.fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
            hi - lo
        };
        let turns = (0..12).map(|i| {
            let (s, c) = (i as f32 * std::f32::consts::PI / 12.0).sin_cos();
            spread(Vec3::new(c, s, 0.0)) / spread(Vec3::new(-s, c, 0.0))
        });
        turns.fold(0.0, f32::max)
    });
    (
        inside.len(),
        long.sum::<f32>() / pattern.shards.len() as f32,
    )
}

#[test]
fn tempered_glass_goes_to_dice_and_ordinary_glass_to_long_shards() {
    for (thick, least) in [(0.006, 40), (0.015, 30)] {
        let mut found = Vec::new();
        for name in ["glass_tempered", "glass"] {
            let mut e = engine();
            let size = Vec3::new(0.12, 0.12, thick);
            let pane = object(&mut e, size, name, edges());
            let done = strike(&mut e, pane, blow(2.0, 30.0));
            assert_eq!(done.len(), 1, "{name} tient");
            let shards = e.world.get::<RubbleShards>(pane).unwrap();
            if name == "glass_tempered" {
                assert_eq!(shards.loose.len(), done[0].pieces, "tout part d'un coup");
                assert!(matches!(
                    e.world.get::<Rubble>(pane).unwrap().cut,
                    Cut::Dice(_)
                ));
            }
            found.push(counted(&e, pane));
        }
        let [(dice, square), (shards, long)] = found[..] else {
            panic!()
        };
        println!("{thick} m : {dice} dés ({square:.1}), {shards} éclats ({long:.1})");
        assert!(dice >= least, "{dice} morceaux dans 50 × 50 mm");
        assert!(shards * 4 < dice, "{shards} contre {dice}");
        assert!(long > square, "{long} contre {square}");
    }
    // Une vraie vitre : de longues pointes, pas des dés.
    let mut e = engine();
    let pane = object(&mut e, Vec3::new(1.0, 1.0, 0.006), "glass", edges());
    let done = strike(&mut e, pane, blow(4.0, 8.0));
    let long = counted(&e, pane).1;
    println!(
        "vitre d'un mètre : {} éclats, {long:.1} fois plus longs que larges",
        done[0].pieces
    );
    assert!(long > 1.8, "{long}");
}

#[test]
fn laminated_glass_cracks_and_stays_until_it_is_pierced() {
    let mut e = engine();
    let pane = object(
        &mut e,
        Vec3::new(1.0, 1.0, 0.0088),
        "glass_laminated",
        edges(),
    );
    let done = strike(&mut e, pane, blow(1.0, 9.0));
    assert_eq!(done[0].cause, "cracked");
    assert!(e.world.get::<Breakable>(pane).is_some(), "il est tombé");
    let cracks = e.world.get::<Fissures>(pane).unwrap();
    assert_eq!(cracks.cracks.len(), 1);
    e.run_ticks(40);
    assert!(e.world.get::<Breakable>(pane).is_some());
    // Une masse lancée fort passe à travers, le reste de la vitre tient au film.
    let done = strike(&mut e, pane, blow(10.0, 25.0));
    assert_eq!(done[0].cause, "impact");
    let shards = e.world.get::<RubbleShards>(pane).unwrap();
    let pattern = e.world.resource::<Ruins>().pattern(pane).unwrap();
    let volume = |i: usize| pattern.shards[i].volume;
    let loose: f32 = shards
        .loose
        .iter()
        .map(|s| volume(usize::from(s.shard)))
        .sum();
    let share = loose / 0.0088;
    println!("troué : {:.1} % tombe", 100.0 * share);
    assert!(share > 0.0 && share < 0.1, "{share}");
}

#[test]
fn a_loaded_slab_cracks_first_and_the_crack_stops_with_the_load() {
    let mut e = engine();
    let slab = object(&mut e, Vec3::new(2.0, 0.05, 0.6), "concrete", edges());
    let limit = resistance_of(&e.world, slab)
        .unwrap()
        .breaking_force(0.1, 0.05) as f32;
    let load = |e: &mut Engine, share: f32| {
        let half = 0.1;
        e.world
            .spawn((
                EntityId(9),
                Transform3d::from_xyz(0.0, 2.025 + half, 0.0),
                RigidBody3d::new(BodyKind::Dynamic),
                Collider3d {
                    density: share * limit / 9.81 / (8.0 * half * half * half),
                    ..Collider3d::new(ColliderShape3d::Box {
                        half_extents: Vec3::splat(half),
                    })
                },
            ))
            .id()
    };
    let depth = |e: &Engine| {
        e.world
            .get::<Fissures>(slab)
            .and_then(|f| f.cracks.first().map(|c| (c.depth, c.at, c.push)))
    };
    let light = load(&mut e, 0.35);
    e.run_ticks(30);
    assert!(depth(&e).is_none(), "{:?}", depth(&e));
    e.world.despawn(light);
    let heavy = load(&mut e, 0.93);
    e.run_ticks(30);
    let (cracked, at, push) = depth(&e).expect("pas de fissure");
    println!("fissure à {cracked} sous {limit} N");
    assert!(cracked > 0.0 && cracked < 1.0);
    // Sous la charge, du côté tendu.
    assert!(at.x.abs() < 0.12 && push.y < -0.9, "{at} {push}");
    e.world.despawn(heavy);
    e.run_ticks(60);
    let after = depth(&e).unwrap().0;
    assert_eq!(after, cracked, "la fissure avance sans charge");
    assert!(e.world.get::<Breakable>(slab).is_some());
    load(&mut e, 1.3);
    e.run_ticks(30);
    assert!(
        e.world.get::<Rubble>(slab).is_some(),
        "la dalle devait céder"
    );
}

#[test]
fn small_blows_end_up_breaking_a_plank() {
    let mut e = engine();
    let plank = object(&mut e, Vec3::new(1.2, 0.2, 0.02), "pine", edges());
    let resistance = resistance_of(&e.world, plank).unwrap();
    let speed = resistance.breaking_speed(&blow(1.0, 1.0), 0.1).unwrap();
    // À 85 % de la charge, le pin tient de l'ordre de deux cents fois ; à 50 %, sans fin.
    for _ in 0..200 {
        assert!(strike(&mut e, plank, blow(1.0, 0.3 * speed)).is_empty());
    }
    assert!(e.world.get::<Fissures>(plank).is_none());
    let mut blows = 0;
    while strike(&mut e, plank, blow(1.0, 0.9 * speed)).is_empty() {
        blows += 1;
        assert!(blows < 5000, "il ne casse jamais");
    }
    println!("cassée au coup {blows}");
    assert!(blows > 3);
    assert_eq!(e.world.get::<Rubble>(plank).unwrap().cut, Cut::Splinters);
}

#[test]
fn wood_cut_across_its_grain_is_weak() {
    let mut e = engine();
    let size = Vec3::new(1.2, 0.2, 0.02);
    let along = object(&mut e, size, "pine", edges());
    let force = |e: &Engine, p| {
        resistance_of(&e.world, p)
            .unwrap()
            .breaking_force(0.02, 0.1)
    };
    let good = force(&e, along);
    e.world.get_mut::<Breakable>(along).unwrap().grain = Some(Grain::Y);
    let bad = force(&e, along);
    assert!(good > 8.0 * bad, "{good} contre {bad}");
}

#[test]
fn the_ball_loses_what_the_fracture_takes() {
    let glass = Vec3::new(1.0, 1.0, 0.006);
    for (name, size, radius, speed, weight) in [
        ("glass", glass, 0.05, 6.0, 1e-3),
        ("glass", Vec3::new(0.6, 0.9, 0.004), 0.03, 3.0, 1e-3),
        ("glass", glass, 0.05, 6.0, 1.0),
        ("concrete", Vec3::new(2.0, 2.0, 0.08), 0.15, 8.0, 1e-3),
        ("brick", Vec3::new(2.0, 2.0, 0.08), 0.15, 8.0, 1e-3),
        ("glass_tempered", glass, 0.06, 14.0, 1e-3),
        ("pine", Vec3::new(1.2, 0.6, 0.02), 0.06, 12.0, 1e-3),
        ("pine", Vec3::new(1.2, 0.6, 0.02), 0.06, 12.0, 1.0),
    ] {
        let mut e = engine();
        e.world.resource_mut::<Physics3dConfig>().gravity = Vec3::ZERO;
        let pane = object(&mut e, size, name, edges());
        let mass = 7850.0 * 4.0 / 3.0 * std::f32::consts::PI * radius * radius * radius;
        let ball = e
            .world
            .spawn((
                EntityId(3),
                Transform3d::from_xyz(0.0, 2.0, radius + 0.5 * size.z + 0.4 * speed / 20.0),
                RigidBody3d {
                    velocity: Vec3::NEG_Z * speed,
                    ..RigidBody3d::new(BodyKind::Dynamic)
                },
                Collider3d {
                    density: 7850.0,
                    ..Collider3d::new(ColliderShape3d::Sphere { radius })
                },
                RealMaterial {
                    material: "steel".into(),
                    finish: "raw".into(),
                    wet: false,
                },
            ))
            .id();
        let energy = |e: &Engine| {
            let v = e.world.get::<RigidBody3d>(ball).unwrap().velocity;
            0.5 * mass * v.length_squared()
        };
        // Des morceaux presque sans masse : la boule ne perd que ce que prend la rupture.
        e.world.get_mut::<Collider3d>(pane).unwrap().density *= weight;
        let before = energy(&e);
        while e.world.resource::<Ruins>().history().count() == 0 {
            e.run_ticks(1);
        }
        e.run_ticks(4);
        let all: Vec<_> = e.world.resource::<Ruins>().history().cloned().collect();
        let taken: f32 = all.iter().map(|r| r.absorbed).sum();
        println!("{} ruptures, {taken:.2} J", all.len());
        let report = all[0].clone();
        // Ce que les morceaux emportent.
        let pattern = e.world.resource::<Ruins>().pattern(pane).unwrap().clone();
        let density = e.world.get::<Rubble>(pane).unwrap().density;
        let flying: f32 = e
            .world
            .get::<RubbleShards>(pane)
            .unwrap()
            .loose
            .iter()
            .map(|s| {
                let m = density * pattern.shards[usize::from(s.shard)].volume;
                0.5 * m * s.velocity.length_squared()
            })
            .sum();
        let lost = before - energy(&e);
        println!(
            "{name} {weight} ({}) : {before:.1} J, perdus {lost:.2}, rupture {:.2} (fissures {:.2}), \
             morceaux {flying:.2}",
            report.pieces, report.absorbed, report.cracks
        );
        if weight < 1.0 {
            // Un choc mou perd autant qu'il donne : le peu d'élan des morceaux compte double.
            let gap = (lost - 2.0 * flying - taken).abs() / taken;
            assert!(gap < 0.1, "{name} : perdu {lost}, pris {taken}");
        } else {
            // Rien n'est créé : la boule paye la rupture et l'élan des morceaux.
            assert!(lost > 0.95 * (report.absorbed + flying));
        }
        if name == "glass" && report.pieces > 12 {
            // Les fissures dessinées coûtent ce qu'a pris la rupture.
            let gap = report.cracks / report.absorbed - 1.0;
            assert!(gap.abs() < 0.25, "{name} : fissures {}", report.cracks);
        }
    }
}

#[test]
fn a_violent_shock_crumbles_a_wall_and_a_slow_one_cracks_it() {
    let pieces = |name: &str, mass: f32, speed: f32| {
        let mut e = engine();
        let foot = Breakable {
            anchors: Anchors::Bottom,
            ..Breakable::default()
        };
        let wall = object(&mut e, Vec3::new(4.0, 3.0, 0.2), name, foot);
        // Une boule d'acier de cette masse.
        let radius = (mass / 7850.0 * 0.75 / std::f32::consts::PI).cbrt();
        let impact = Impact {
            radius,
            ..blow(mass, speed)
        };
        let hit = strike(&mut e, wall, impact);
        println!("{name}, {mass} kg à {speed} m/s : {:?}", hit.first());
        hit.first().map_or(0, |r| r.pieces)
    };
    // Une demi-tonne lancée à 90 km/h : 156 kJ, le mur part en gravats et non en grandes dalles.
    for name in ["brick", "concrete"] {
        assert!(pieces(name, 500.0, 25.0) > 50, "{name}");
    }
    // La même masse poussée au pas : quelques pans.
    assert!((1..=20).contains(&pieces("brick", 500.0, 2.0)));
}
