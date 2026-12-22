//! Constructions des joueurs rendues porteuses (phase 160) : la maison tient, ce que portait
//! un mur retiré tombe, une pièce posée contre elle porte aussi, et sa ruine est gardée.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use bevy_ecs::entity::Entity;
use glam::Vec3;
use se_building::{Actor, BuildPiece, BuildRequest, ObjectData, PieceKind, snapshot};
use se_command::{Command, CommandHistory, CommandSource, EntityId};
use se_core::Engine;
use se_destruction::structure::build::{
    StructureKind, StructureRequest, describe_structures, structure_command,
};
use se_destruction::structure::pieces::ruined;
use se_destruction::{Impact, Rubble, RubbleShards, Ruins, StructurePart};
use se_ecs::Transform3d;
use se_nav::NavObstacle;
use se_physics::{Collider3d, ColliderShape3d, Physics3dConfig};

fn engine() -> Engine {
    let mut e = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut e.registry).unwrap();
    se_destruction::register_destruction_components(&mut e.registry).unwrap();
    se_destruction::install_physics_with_destruction(&mut e, Physics3dConfig::default());
    se_building::install_engine(&mut e).unwrap();
    e.world.spawn((
        EntityId(900_000),
        Transform3d::from_xyz(0.0, -0.5, 0.0),
        Collider3d::new(ColliderShape3d::Box {
            half_extents: Vec3::new(50.0, 0.5, 50.0),
        }),
    ));
    e
}

fn place(e: &mut Engine, kind: PieceKind, cell: [i32; 3], rotation: u8) -> u64 {
    let request = BuildRequest::Place {
        kind,
        cell,
        rotation,
    };
    let done = se_building::apply(&mut e.world, &e.registry, &Actor::System, &request).unwrap();
    done.uid.unwrap()
}

/// Maison d'une case de large et deux de long, à un étage et un toit.
fn house(e: &mut Engine) {
    use PieceKind::{Door, Floor, Foundation, Roof, Wall, Window};
    for z in 0..2 {
        place(e, Foundation, [0, 0, z], 0);
    }
    for level in 0..2 {
        let front = if level == 0 { Door } else { Window };
        place(e, front, [0, level, 0], 2);
        place(e, Wall, [0, level, 1], 0);
        for z in 0..2 {
            place(e, Wall, [0, level, z], 1);
            place(e, Wall, [0, level, z], 3);
            let top = if level == 0 { Floor } else { Roof };
            place(e, top, [0, level + 1, z], 0);
        }
    }
}

fn bear(e: &mut Engine) -> usize {
    let request = StructureRequest {
        kind: Some(StructureKind::Pieces),
        ..StructureRequest::default()
    };
    let made = structure_command(&mut e.world, &e.registry, &request).unwrap();
    let command: Command = made.plan.command;
    CommandHistory::default()
        .execute(&mut e.world, &e.registry, CommandSource::Editor, command)
        .unwrap();
    made.parts.len()
}

fn piece(e: &mut Engine, uid: u64) -> Entity {
    let all = e.world.resource::<se_building::WorldObjects>();
    all.entity(uid).unwrap()
}

fn uid_at(e: &mut Engine, kind: PieceKind, cell: [i32; 3], rotation: u8) -> u64 {
    let mut query = e.world.query::<(&BuildPiece, &se_building::WorldObject)>();
    let found = query
        .iter(&e.world)
        .find(|(p, _)| p.kind == kind && p.cell == cell && p.rotation == rotation);
    found.unwrap().1.uid
}

#[test]
fn a_house_stands_and_loses_what_its_walls_carried() {
    let mut e = engine();
    house(&mut e);
    assert_eq!(bear(&mut e), 17, "toutes les pièces sauf la porte");
    e.run_ticks(100);
    let state = describe_structures(&mut e.world, None);
    for key in ["fallen", "broken", "problems"] {
        assert_eq!(
            state[key],
            serde_json::json!([]),
            "elle tombe toute seule : {key}"
        );
    }
    // Une pièce posée contre la maison porte aussi, une pièce au loin non.
    let near = place(&mut e, PieceKind::Foundation, [1, 0, 0], 0);
    let far = place(&mut e, PieceKind::Foundation, [6, 0, 0], 0);
    e.run_ticks(1);
    let (near, far) = (piece(&mut e, near), piece(&mut e, far));
    assert!(e.world.get::<StructurePart>(near).is_some());
    assert!(e.world.get::<StructurePart>(far).is_none());

    // Les murs du rez-de-chaussée disparaissent : l'étage tombe, les fondations restent.
    for (z, rotation) in [(0, 1), (0, 3), (1, 0), (1, 1), (1, 3)] {
        let wall = uid_at(&mut e, PieceKind::Wall, [0, 0, z], rotation);
        let wall = piece(&mut e, wall);
        e.world.despawn(wall);
    }
    e.run_ticks(200);
    for z in 0..2 {
        for (kind, level, falls) in [
            (PieceKind::Foundation, 0, false),
            (PieceKind::Floor, 1, true),
            (PieceKind::Roof, 2, true),
        ] {
            let uid = uid_at(&mut e, kind, [0, level, z], 0);
            let entity = piece(&mut e, uid);
            assert_eq!(ruined(&e.world, entity), falls, "{kind:?} {level} {z}");
        }
    }
}

#[test]
fn a_broken_piece_leaves_its_place_and_survives_a_restart() {
    let mut e = engine();
    house(&mut e);
    bear(&mut e);
    e.run_ticks(20);
    let uid = uid_at(&mut e, PieceKind::Wall, [0, 0, 0], 1);
    let wall = piece(&mut e, uid);
    assert!(e.world.get::<NavObstacle>(wall).is_some());
    let at = e.world.get::<Transform3d>(wall).unwrap().translation;
    let ram = Impact {
        point: at,
        direction: Vec3::NEG_X,
        speed: 15.0,
        mass: 2000.0,
        radius: 0.5,
        young: 2e11,
    };
    e.world.resource_mut::<Ruins>().strike(wall, None, ram);
    // Rien ne jaillit du tas : un éclat pincé ne part pas plus vite que ce qui l'a poussé.
    let mut fastest = 0.0_f32;
    for _ in 0..200 {
        e.run_ticks(1);
        let mut all = e.world.query::<&RubbleShards>();
        let loose = all.iter(&e.world).flat_map(|s| &s.loose);
        fastest = loose.fold(fastest, |m, s| m.max(s.velocity.length()));
    }
    assert!(fastest < 20.0, "un morceau part à {fastest} m/s");
    // Le tas finit de se poser : un morceau qui roule encore au moment de la sauvegarde continue
    // sa chute après le redémarrage, et n'est donc pas comparé.
    let moving = |e: &mut Engine| {
        let mut all = e.world.query::<&RubbleShards>();
        let loose = all.iter(&e.world).flat_map(|s| &s.loose);
        loose.filter(|s| !s.resting).count()
    };
    for _ in 0..100 {
        if moving(&mut e) == 0 {
            break;
        }
        e.run_ticks(10);
    }
    let restless = moving(&mut e);
    assert!(
        restless <= 4,
        "{restless} morceaux bougent encore après une minute"
    );
    assert!(e.world.get::<Rubble>(wall).is_some());
    assert!(e.world.get::<NavObstacle>(wall).is_none());
    let before = snapshot(&mut e.world, &e.registry);

    let mut again = engine();
    let report = se_building::load_objects(&mut again.world, &again.registry, before.clone());
    assert_eq!(report.errors, Vec::<String>::new());
    again.run_ticks(40);
    let back = piece(&mut again, uid);
    assert_eq!(
        again.world.get::<Rubble>(back),
        e.world.get::<Rubble>(wall),
        "pas la même découpe"
    );
    let shards = |e: &Engine, w: Entity| e.world.get::<RubbleShards>(w).unwrap().clone();
    let (a, b) = (shards(&e, wall), shards(&again, back));
    assert_eq!(a.loose.len(), b.loose.len());
    for (a, b) in a.loose.iter().zip(&b.loose).filter(|(a, _)| a.resting) {
        assert!(a.position.distance(b.position) < 0.1, "{a:?} {b:?}");
    }
    let count = |all: &[ObjectData]| {
        all.iter()
            .filter(|o| o.data.get("Rubble").is_some())
            .count()
    };
    let after = snapshot(&mut again.world, &again.registry);
    assert_eq!(count(&before), count(&after));

    // Un mur brisé laisse sa place : on en pose un neuf.
    place(&mut again, PieceKind::Wall, [0, 0, 0], 1);
}
