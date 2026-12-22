//! Structures : une poutre casse à la charge de la formule, un immeuble perd la partie que
//! portaient les poteaux retirés, le métal plie, et tout se répare.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use bevy_ecs::entity::Entity;
use glam::Vec3;
use se_command::{Command, CommandHistory, EntityId, CommandSource, Signals};
use se_core::Engine;
use se_destruction::structure::build::{
    BlastRequest, PushRequest, StructureKind, StructurePlan, StructureRequest, blast,
    describe_structures,
    structure_command,
};
use se_destruction::structure::step::Structures;
use se_destruction::{
    Fallen, Impact, Rubble, RubbleShards, Ruins, StructureWear, install_physics_with_destruction,
};
use se_ecs::Transform3d;
use se_physics::{Collider3d, ColliderShape3d, Physics3dConfig};
use serde_json::json;

fn engine() -> Engine {
    let mut e = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut e.registry).unwrap();
    se_destruction::register_destruction_components(&mut e.registry).unwrap();
    install_physics_with_destruction(&mut e, Physics3dConfig::default());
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
        position: Some(at),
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
        let st = describe_structures(&mut e.world, None);
        println!("DBG {} {}", st["totals"], st["breaks"].as_array().unwrap().iter().rev().take(6).map(|b| format!("{} {} by{} F{:.0} v{:.1} d{}", made.parts.iter().find(|p| Some(p.0.0)==b["id"].as_u64()).map_or("", |p| &p.1), b["cause"], b["by"], b["force"].as_f64().unwrap(), b["speed"].as_f64().unwrap(), b["detached"])).collect::<Vec<_>>().join(" ; "));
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
        assert_eq!(down, carried(name), "{name}");
    }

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
    h.undo(&mut e.world, &e.registry, CommandSource::Editor).unwrap();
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
            let post = alone(StructureKind::Post, "steel", [0.04, 2.0, 0.4], [x, 0.0, 0.0]);
            make(&mut e, &mut h, &post);
        }
        let mut beam = alone(StructureKind::Beam, material, size, [0.0, 2.0, 0.0]);
        beam.resting = Some(true);
        beam.rebar = Some(0.0).filter(|_| material == "concrete");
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
        let known = 8.0 * law.bending * modulus / span / 9.81
            - law.density * f64::from(long * high * wide);
        let found = f64::from(breaking_load(material, [long, high, wide], known as f32));
        println!("{material} : casse à {found:.0} kg, formule {known:.0} kg");
        assert!((found / known - 1.0).abs() < 0.1, "{material} : {found} / {known}");
    }
}

#[test]
fn a_steel_post_bends_under_a_car_and_tears_under_a_truck() {
    for (mass, speed, torn) in [(50.0, 1.0, false), (1200.0, 5.0, false), (20_000.0, 25.0, true)] {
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
            let request = BlastRequest {
                position: Some([0.0, 1.0, 5.0]),
                tnt: Some(tnt),
            };
            blast(&mut e.world, &request).unwrap();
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
