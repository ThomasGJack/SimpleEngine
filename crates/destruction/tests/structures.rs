//! Structures : une poutre casse à la charge de la formule, un immeuble perd la partie que
//! portaient les poteaux retirés, le métal plie, et tout se répare.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use glam::Vec3;
use se_command::{Command, CommandHistory, CommandSource, EntityId, Signals};
use se_core::Engine;
use se_destruction::structure::build::{
    PushRequest, StructureKind, StructurePlan, StructureRequest, describe_structures,
    structure_command,
};
use se_destruction::structure::step::Structures;
use se_destruction::{
    Fallen, Impact, Rubble, RubbleShards, Ruins, StructureWear, install_physics_with_destruction,
};
use se_ecs::entity::Entity;
use se_ecs::{Heat, Transform3d};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, Physics3d, Physics3dConfig, RigidBody3d, SolverKind,
};
use serde_json::json;

fn engine() -> Engine {
    engine_with(SolverKind::default())
}

fn engine_with(solver: SolverKind) -> Engine {
    let mut e = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut e.registry).unwrap();
    se_destruction::register_destruction_components(&mut e.registry).unwrap();
    let config = Physics3dConfig {
        solver,
        ..Physics3dConfig::default()
    };
    install_physics_with_destruction(&mut e, config);
    e.world.insert_resource(Signals::default());
    e.world.spawn((
        EntityId(900_000),
        Transform3d::from_xyz(0.0, -0.5, 0.0),
        Collider3d::new(ColliderShape3d::Box {
            half_extents: Vec3::new(50.0, 0.5, 50.0),
        }),
    ));
    e
}

fn run(e: &mut Engine, history: &mut CommandHistory, command: Command) {
    history
        .execute(&mut e.world, &e.registry, CommandSource::Editor, command)
        .unwrap();
}

fn make(e: &mut Engine, history: &mut CommandHistory, request: &StructureRequest) -> StructurePlan {
    let registry = e.registry.clone();
    let made = structure_command(&mut e.world, &registry, request).unwrap();
    run(e, history, made.plan.command.clone());
    made
}

fn entity(e: &mut Engine, id: EntityId) -> Entity {
    se_command::entity_by_id(&mut e.world, id).unwrap()
}

fn alone(kind: StructureKind, material: &str, size: [f32; 3], at: [f32; 3]) -> StructureRequest {
    StructureRequest {
        kind: Some(kind),
        material: Some(material.into()),
        size: Some(size),
        position: Some(at.map(f64::from)),
        ..StructureRequest::default()
    }
}

#[test]
fn a_building_loses_only_what_two_posts_carried() {
    let mut e = engine();
    let mut h = CommandHistory::default();
    let made = make(
        &mut e,
        &mut h,
        &StructureRequest {
            kind: Some(StructureKind::Building),
            ..StructureRequest::default()
        },
    );
    e.run_ticks(100);
    let state = describe_structures(&mut e.world, None);
    for key in ["fallen", "broken", "problems", "breaks"] {
        assert_eq!(state[key], json!([]), "il tombe tout seul : {key}");
    }
    assert_eq!(state["totals"]["parts"], json!(made.parts.len()));

    let id = |name: &str| made.parts.iter().find(|p| p.1.ends_with(name)).unwrap().0;
    for name in ["poteau A1 étage 0", "poteau A2 étage 0"] {
        run(&mut e, &mut h, Command::DeleteEntity { id: id(name) });
    }
    let mut longest = std::time::Duration::ZERO;
    for _ in 0..200 {
        let clock = std::time::Instant::now();
        e.run_ticks(1);
        longest = longest.max(clock.elapsed());
    }
    let state = describe_structures(&mut e.world, None);
    println!("{} ; tick le plus long {longest:?}", state["totals"]);
    // Les deux poteaux portaient tout ce qui est à gauche de la file B, sauf la file 3.
    let carried = |name: &str| {
        let at = name.split(' ').nth(2).unwrap_or("");
        let what = name.split(' ').nth(1).unwrap_or("");
        match what {
            "poteau" => (at == "A1" || at == "A2") && !name.ends_with("étage 0"),
            "poutre" => at == "A1" || at == "A2",
            _ => at.starts_with('A'),
        }
    };
    let mut wrong = Vec::new();
    for (id, name) in &made.parts {
        let Ok(entity) = se_command::entity_by_id(&mut e.world, *id) else {
            continue;
        };
        let part = e.world.resource::<Structures>().state(entity);
        let down = e.world.get::<Fallen>(entity).is_some()
            || part.is_none_or(|p| p.links == 0)
            || e.world.get::<RubbleShards>(entity).is_some_and(|s| {
                let pieces = e.world.resource::<Ruins>().pattern(entity).unwrap();
                s.loose.len() > pieces.shards.len() / 2
            });
        if down != carried(name) {
            wrong.push((name.as_str(), down));
        }
    }
    // Les gravats de la file A frôlent la file B : sur 140 départs différents, ils y cassent une
    // fois sur quatre un à trois voisins, surtout des chaînages. Rien d'autre ne bouge.
    let brushed = |name: &str| {
        ["chaînage B1", "chaînage B2", "dalle B1", "dalle B2"]
            .iter()
            .any(|near| name.contains(near))
    };
    let touched = wrong.len();
    wrong.retain(|(name, down)| !(*down && brushed(name)));
    let touched = touched - wrong.len();
    assert!(touched <= 3, "{touched} voisins cassés");
    assert!(wrong.is_empty(), "{wrong:?}");

    // Tout se remet en place, et tient.
    let whole = make(
        &mut e,
        &mut h,
        &StructureRequest {
            repair: true,
            ..StructureRequest::default()
        },
    );
    assert!(whole.parts.len() >= 37);
    h.undo(&mut e.world, &e.registry, CommandSource::Editor)
        .unwrap();
}

/// Charge (kg) sous laquelle une poutre posée sur deux poteaux cède, par dichotomie.
fn breaking_load(material: &str, size: [f32; 3], guess: f32) -> f32 {
    let (mut low, mut high) = (0.3 * guess, 3.0 * guess);
    for _ in 0..9 {
        let load = 0.5 * (low + high);
        let mut e = engine();
        let mut h = CommandHistory::default();
        let far = 0.5 * size[0] - 0.02;
        for x in [-far, far] {
            let post = alone(
                StructureKind::Post,
                "steel",
                [0.04, 2.0, 0.4],
                [x, 0.0, 0.0],
            );
            make(&mut e, &mut h, &post);
        }
        let mut beam = alone(StructureKind::Beam, material, size, [0.0, 2.0, 0.0]);
        beam.resting = Some(true);
        beam.rebar = (material == "concrete").then_some(0.0);
        beam.load = Some(load);
        let beam = make(&mut e, &mut h, &beam).plan.id;
        e.run_ticks(10);
        let beam = entity(&mut e, beam);
        if e.world.get::<Rubble>(beam).is_some() {
            high = load;
        } else {
            assert!(e.world.get::<Fallen>(beam).is_none(), "{load} kg : glisse");
            low = load;
        }
    }
    0.5 * (low + high)
}

#[test]
fn a_loaded_beam_breaks_at_the_load_of_the_formula() {
    // σ = M/W et M = q·L²/8 : q·L = 8·f·W/L, moins son propre poids.
    let library = se_matter::Library::builtin().unwrap();
    for material in ["pine", "concrete"] {
        let law = se_destruction::structure::law::Law::of(library, material).unwrap();
        let [long, high, wide] = [5.0_f32, 0.2, 0.2];
        let modulus = f64::from(wide * high * high) / 6.0;
        let span = f64::from(long) - 0.04;
        let known =
            8.0 * law.bending * modulus / span / 9.81 - law.density * f64::from(long * high * wide);
        let found = f64::from(breaking_load(material, [long, high, wide], known as f32));
        println!("{material} : casse à {found:.0} kg, formule {known:.0} kg");
        assert!(
            (found / known - 1.0).abs() < 0.1,
            "{material} : {found} / {known}"
        );
    }
}

#[test]
fn a_steel_post_bends_under_a_car_and_tears_under_a_truck() {
    for (mass, speed, torn) in [
        (50.0, 1.0, false),
        (1200.0, 5.0, false),
        (20_000.0, 25.0, true),
    ] {
        let mut e = engine();
        let mut h = CommandHistory::default();
        let post = alone(StructureKind::Post, "steel", [0.15, 3.0, 0.15], [0.0; 3]);
        let id = make(&mut e, &mut h, &post).plan.id;
        e.run_ticks(3);
        let post = entity(&mut e, id);
        e.world.resource_mut::<Ruins>().strike(
            post,
            None,
            Impact {
                point: Vec3::new(-0.075, 0.6, 0.0),
                direction: Vec3::X,
                speed,
                mass,
                radius: 0.3,
                young: 2.1e11,
            },
        );
        e.run_ticks(10);
        let wear = e.world.get::<StructureWear>(post);
        let bent = wear.is_some_and(|w| w.straight.is_some());
        let state = describe_structures(&mut e.world, Some(id));
        println!("{mass} kg à {speed} m/s : plié {bent}, {}", state["breaks"]);
        if torn {
            assert!(!standing(&e, post), "{state}");
        } else {
            assert_eq!(bent, speed > 2.0, "{state}");
            assert!(standing(&e, post));
        }
        if bent && !torn {
            // Il penche dans le sens du choc.
            let top = e.world.get::<Collider3d>(post).unwrap().shape.bounds().1;
            println!("{top:?}");
            assert!(top.x > 0.1);
            let fixed = StructureRequest {
                id: Some(id),
                repair: true,
                ..StructureRequest::default()
            };
            make(&mut e, &mut h, &fixed);
            e.run_ticks(3);
            assert!(e.world.get::<StructureWear>(post).is_none());
            assert!(matches!(
                e.world.get::<Collider3d>(post).unwrap().shape,
                ColliderShape3d::Box { .. }
            ));
        }
    }
}

fn standing(e: &Engine, entity: Entity) -> bool {
    e.world.get::<Fallen>(entity).is_none() && e.world.get::<Rubble>(entity).is_none()
}

#[test]
fn a_push_and_a_blast_topple_a_wall_that_stands_otherwise() {
    for (tnt, falls) in [(0.0, false), (0.05, false), (20.0, true)] {
        let mut e = engine();
        let mut h = CommandHistory::default();
        let wall = alone(StructureKind::Wall, "brick", [4.0, 2.8, 0.2], [0.0; 3]);
        let id = make(&mut e, &mut h, &wall).plan.id;
        e.run_ticks(5);
        if tnt > 0.0 {
            let mut all = e.world.resource_mut::<Structures>();
            all.explode(Vec3::new(0.0, 1.0, 5.0), tnt);
        }
        e.run_ticks(20);
        let wall = entity(&mut e, id);
        assert_eq!(!standing(&e, wall), falls, "{tnt} kg de TNT");
        if tnt == 0.0 {
            let push = PushRequest {
                id: Some(id),
                force: Some([0.0, 0.0, 60_000.0]),
                seconds: Some(0.5),
                ..PushRequest::default()
            };
            se_destruction::structure::build::push(&mut e.world, &push).unwrap();
            e.run_ticks(20);
            assert!(!standing(&e, wall), "60 kN");
        }
    }
}

/// Un poteau d'acier porte une dalle de béton ; le feu lui retire sa résistance, il cède, et la
/// dalle tombe. Tiède, il tient.
#[test]
fn a_steel_post_gives_way_in_a_fire() {
    let mut e = engine();
    let mut h = CommandHistory::default();
    let post = alone(StructureKind::Post, "steel", [0.06, 2.8, 0.06], [0.0; 3]);
    let post = make(&mut e, &mut h, &post).plan.id;
    let slab = alone(
        StructureKind::Slab,
        "concrete",
        [2.0, 0.2, 2.0],
        [0.0, 2.8, 0.0],
    );
    let slab = make(&mut e, &mut h, &slab).plan.id;
    e.run_ticks(20);
    let (post, slab) = (entity(&mut e, post), entity(&mut e, slab));
    for (strength, holds) in [(1.0, true), (0.7, true), (0.02, false)] {
        let heat = Heat {
            strength,
            ..Heat::default()
        };
        e.world.entity_mut(post).insert(heat);
        e.run_ticks(60);
        assert_eq!(standing(&e, slab), holds, "{strength}");
    }
}

/// Une voiture (une caisse simulée de 1,4 t) lancée sur un poteau de béton armé le casse à
/// 90 km/h, avec ce qu'il portait ; à 4 km/h, il tient.
#[test]
fn a_car_takes_a_post_and_what_it_carried() {
    for (speed, holds) in [(1.1, true), (25.0, false)] {
        let mut e = engine();
        let mut h = CommandHistory::default();
        let post = alone(StructureKind::Post, "concrete", [0.2, 2.8, 0.2], [0.0; 3]);
        make(&mut e, &mut h, &post);
        let slab = alone(
            StructureKind::Slab,
            "concrete",
            [2.0, 0.2, 2.0],
            [0.0, 2.8, 0.0],
        );
        let slab = make(&mut e, &mut h, &slab).plan.id;
        e.run_ticks(10);
        let half_extents = Vec3::new(2.0, 0.6, 0.9);
        e.world.spawn((
            EntityId(900_001),
            Transform3d::from_xyz(-2.6, 0.75, 0.0),
            Collider3d {
                density: 1400.0 / (8.0 * half_extents.element_product()),
                ..Collider3d::new(ColliderShape3d::Box { half_extents })
            },
            RigidBody3d {
                velocity: Vec3::X * speed,
                ..RigidBody3d::new(BodyKind::Dynamic)
            },
        ));
        e.run_ticks(60);
        let slab = entity(&mut e, slab);
        assert_eq!(standing(&e, slab), holds, "{speed} m/s");
    }
}

/// Un abri de quatre poteaux et d'une dalle, soufflé à 4,5 m : plus la charge est forte, plus il
/// souffre. Un pétard ne le renverse pas, et les poteaux cassent avant que la dalle ait bougé.
#[test]
fn a_stronger_blast_never_spares_a_shelter() {
    for (material, side) in [("pine", 0.1), ("pine", 0.2), ("concrete", 0.2)] {
        let mut fell = false;
        for tnt in [0.3, 1.0, 3.0, 10.0, 30.0, 100.0, 400.0] {
            let mut e = engine();
            let mut h = CommandHistory::default();
            let mut posts = Vec::new();
            for (x, z) in [(-1.8, -1.8), (1.8, -1.8), (-1.8, 1.8), (1.8, 1.8)] {
                let post = alone(
                    StructureKind::Post,
                    material,
                    [side, 2.8, side],
                    [x, 0.0, z],
                );
                posts.push(make(&mut e, &mut h, &post).plan.id);
            }
            let size = [4.0, 0.2, 4.0];
            let slab = alone(StructureKind::Slab, "concrete", size, [0.0, 2.8, 0.0]);
            let slab = make(&mut e, &mut h, &slab).plan.id;
            e.run_ticks(20);
            let mut all = e.world.resource_mut::<Structures>();
            all.explode(Vec3::new(0.0, 1.0, -6.0), tnt);
            e.run_ticks(60);
            let slab = entity(&mut e, slab);
            let falls = !standing(&e, slab);
            let what = format!("{material} de {side} m, {tnt} kg de TNT");
            assert!(falls || !fell, "{what} : l'abri tient, pas avec moins");
            fell = falls;
            match tnt {
                0.3 => assert!(!falls, "{what} : tombe"),
                t if t >= 30.0 => {
                    for post in &posts {
                        let post = entity(&mut e, *post);
                        assert!(!standing(&e, post), "{what} : un poteau tient");
                    }
                }
                _ => {}
            }
        }
        assert!(fell, "{material} de {side} m");
    }
}

/// À 20 km du centre du monde, un abri tient, puis tombe au même endroit et de la même façon
/// qu'au centre quand on lui retire deux poteaux.
#[test]
fn a_shelter_falls_the_same_far_from_the_centre() {
    let mut seen = Vec::new();
    for far in [0.0, 20_480.0] {
        let mut e = engine();
        let mut h = CommandHistory::default();
        e.world.spawn((
            EntityId(900_002),
            Transform3d::from_xyz(far, -0.5, 200.0),
            Collider3d::new(ColliderShape3d::Box {
                half_extents: Vec3::new(50.0, 0.5, 50.0),
            }),
        ));
        let mut posts = Vec::new();
        for (x, z) in [(-1.75, -1.75), (1.75, -1.75), (-1.75, 1.75), (1.75, 1.75)] {
            let at = [far + x, 0.0, 200.0 + z];
            let post = alone(StructureKind::Post, "concrete", [0.25, 2.75, 0.25], at);
            posts.push(make(&mut e, &mut h, &post).plan.id);
        }
        let size = [4.0, 0.25, 4.0];
        let slab = alone(StructureKind::Slab, "concrete", size, [far, 2.75, 200.0]);
        let slab = make(&mut e, &mut h, &slab).plan.id;
        e.run_ticks(40);
        let slab = entity(&mut e, slab);
        assert!(standing(&e, slab), "à {far} m, l'abri tombe tout seul");
        for id in &posts[..2] {
            run(&mut e, &mut h, Command::DeleteEntity { id: *id });
        }
        e.run_ticks(100);
        assert!(!standing(&e, slab), "à {far} m, la dalle reste en l'air");
        let at = e.world.get::<Transform3d>(slab).unwrap().position();
        let loose = e.world.get::<RubbleShards>(slab);
        let shards = loose.map_or(0, |s| s.loose.len());
        seen.push((at - glam::DVec3::new(far.into(), 0.0, 0.0), shards));
    }
    println!("{seen:?}");
    assert!(seen[0].0.distance(seen[1].0) < 0.05, "{seen:?}");
    assert_eq!(seen[0].1, seen[1].1);
}

/// Morceaux encore en mouvement 40 s après la chute d'un angle d'immeuble.
fn still_moving(shift: u64, solver: SolverKind) -> (usize, usize) {
    let mut e = engine_with(solver);
    let mut h = CommandHistory::default();
    let made = make(
        &mut e,
        &mut h,
        &StructureRequest {
            kind: Some(StructureKind::Building),
            // Un autre endroit, un autre instant : un autre tas.
            position: Some([0.37 * (shift / 8) as f64, 0.0, 0.0]),
            ..StructureRequest::default()
        },
    );
    e.run_ticks(100 + shift);
    let id = |name: &str| made.parts.iter().find(|p| p.1.ends_with(name)).unwrap().0;
    for name in ["poteau A1 étage 0", "poteau A2 étage 0"] {
        run(&mut e, &mut h, Command::DeleteEntity { id: id(name) });
    }
    for _ in 0..800 {
        e.run_ticks(1);
        // Ses éclats sont emmêlés mais peu nombreux : sans choix, l'immeuble reste à Rapier.
        let own = e.world.resource::<Physics3d>().stats().own_solver;
        assert!(!own || solver == SolverKind::Simple, "{solver:?}");
    }
    let mut q = e.world.query::<&RubbleShards>();
    let loose: Vec<_> = q.iter(&e.world).flat_map(|s| &s.loose).collect();
    for s in loose.iter().filter(|s| !s.resting) {
        println!(
            "départ {shift}, {solver:?} : éclat {} à {:.2?}, {:.3?} m/s, {:.2?} rad/s",
            s.shard, s.position, s.velocity, s.spin
        );
    }
    (loose.iter().filter(|s| !s.resting).count(), loose.len())
}

/// Un seul éclat qui tremblait remettait tout son tas en mouvement : ces départs ne se
/// posaient jamais. Le départ 5 faisait partir un calcul à l'infini, et le tas était mis hors jeu ;
/// au 32, un éclat basculait sans fin d'un coin à l'autre.
#[test]
fn every_heap_of_rubble_comes_to_rest() {
    for solver in [SolverKind::Auto, SolverKind::Simple] {
        let seen: Vec<_> = std::thread::scope(|scope| {
            let runs: Vec<_> = [1, 2, 5, 11, 19, 32]
                .map(|shift| scope.spawn(move || still_moving(shift, solver)))
                .into_iter()
                .collect();
            runs.into_iter().map(|r| r.join().unwrap()).collect()
        });
        for (moving, all) in &seen {
            assert!(*all > 20, "{seen:?}");
            assert_eq!(
                *moving, 0,
                "{solver:?}, des gravats bougent encore : {seen:?}"
            );
        }
    }
}

/// Le même contrôle sur soixante-douze tas : un tas qui ne se pose pas tient souvent à un seul
/// départ.
#[test]
#[ignore = "balayage de soixante-douze effondrements : deux minutes"]
fn a_sweep_of_heaps_comes_to_rest() {
    let shifts: Vec<u64> = (1..=72).collect();
    let mut restless = Vec::new();
    for four in shifts.chunks(4) {
        let seen: Vec<_> = std::thread::scope(|scope| {
            let runs: Vec<_> = (four.iter())
                .map(|shift| {
                    scope.spawn(move || (*shift, still_moving(*shift, SolverKind::Simple)))
                })
                .collect();
            runs.into_iter().map(|r| r.join().unwrap()).collect()
        });
        restless.extend(seen.into_iter().filter(|(_, (moving, _))| *moving > 0));
    }
    assert!(
        restless.is_empty(),
        "départ, éclats qui bougent : {restless:?}"
    );
}
