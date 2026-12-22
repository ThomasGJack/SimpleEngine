//! Intérieurs sans chargement et instances isolées (phase 27).

#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use glam::Vec2;
use se_command::{Command, CommandHistory, CommandSource, EntityId, entity_by_id};
use se_core::{SceneEntity, SceneFile};
use se_ecs::Name;
use se_world::{
    CellKey, CellState, Dormant, InstanceTemplate, InteriorDef, PartitionOptions, Space,
    StreamingConfig, WorldFile, WorldStreamer, entities_in_space, partition_scene, render_preview,
    tile_scene_text,
};
use serde_json::json;

fn scene(prefix: &str, n: usize, area: f32, origin: [f32; 2]) -> SceneFile {
    SceneFile {
        version: 1,
        entities: (0..n)
            .map(|i| SceneEntity {
                id: None,
                components: serde_json::from_value(json!({
                    "Name": format!("{prefix}_{i}"),
                    "Transform3d": { "translation": [
                        origin[0] + (i as f32 * 37.0) % area, 0.0, origin[1] + (i as f32 * 53.0) % area
                    ] }
                }))
                .unwrap(),
            })
            .collect(),
    }
}

/// Ville 4×4 tuiles de 64 m, une maison (intérieur) et un modèle de donjon.
fn build(dir: &Path) -> PathBuf {
    let town = partition_scene(
        &scene("rue", 160, 256.0, [0.0, 0.0]),
        &PartitionOptions {
            name: "ville".into(),
            map_id: 1,
            tile_size: 64.0,
            first_id: 1_000,
        },
    )
    .unwrap();
    town.write(&dir.join("ville")).unwrap();
    let dungeon = partition_scene(
        &scene("donjon", 40, 128.0, [0.0, 0.0]),
        &PartitionOptions {
            name: "donjon".into(),
            map_id: 2,
            tile_size: 64.0,
            first_id: 50_000,
        },
    )
    .unwrap();
    dungeon.write(&dir.join("donjon")).unwrap();

    // Intérieur : 12 meubles placés loin sous la carte (coordonnées propres à l'intérieur).
    let mut house = scene("meuble", 12, 10.0, [5000.0, 5000.0]);
    for (i, e) in house.entities.iter_mut().enumerate() {
        e.components.insert("WorldId".into(), json!(9_000 + i));
    }
    std::fs::create_dir_all(dir.join("ville/interiors")).unwrap();
    std::fs::write(
        dir.join("ville/interiors/maison.sescene"),
        tile_scene_text(&house),
    )
    .unwrap();

    let path = dir.join("ville/ville.seworld");
    let mut file = WorldFile::load(&path).unwrap();
    file.id_range[1] = file.id_range[1].max(9_011);
    file.interiors.push(InteriorDef {
        id: 1,
        name: "maison".into(),
        door: [200.0, 200.0],
        preload_radius: 40.0,
        spawn: [5005.0, 0.0, 5005.0],
        file: "interiors/maison.sescene".into(),
        entities: 12,
    });
    file.instance_templates.push(InstanceTemplate {
        name: "donjon".into(),
        world: "../donjon/donjon.seworld".into(),
        entrance: [10.0, 10.0],
    });
    std::fs::write(&path, file.to_json()).unwrap();
    path
}

fn config() -> StreamingConfig {
    StreamingConfig {
        load_radius: 96.0,
        unload_margin: 32.0,
        ..StreamingConfig::default()
    }
}

#[test]
fn interior_is_preloaded_and_entered_without_loading() {
    let dir = common::temp_dir("interior");
    let path = build(&dir);
    let registry = common::registry();
    let mut world = common::world();
    let mut streamer = WorldStreamer::new(&registry, config());
    let map = streamer.open_map(&mut world, &path).unwrap();
    let interior = Space {
        map,
        instance: 0,
        interior: 1,
    };

    // Marche vers la porte à 10 m/s, 60 images/s (temps réel ×16).
    let mut pos = Vec2::new(20.0, 20.0);
    streamer.set_source("joueur", map, 0, pos, None).unwrap();
    assert!(streamer.flush(&mut world, Duration::from_secs(10)));
    assert_eq!(
        streamer.cell_state(map, 0, CellKey::Interior(1)),
        CellState::Unloaded
    );
    let door = Vec2::new(200.0, 200.0);
    let dt: f32 = 1.0 / 60.0;
    while pos.distance(door) > 2.0 {
        pos += (door - pos).normalize() * (10.0 * dt).min(pos.distance(door));
        streamer.set_source("joueur", map, 0, pos, None).unwrap();
        streamer.update(&mut world, dt);
        std::thread::sleep(Duration::from_secs_f32(dt / 16.0));
    }
    // Préchargé, mais inactif tant que personne n'est entré.
    assert_eq!(
        streamer.cell_state(map, 0, CellKey::Interior(1)),
        CellState::Loaded
    );
    let mut dormant = world.query_filtered::<&Name, bevy_ecs::query::With<Dormant>>();
    assert_eq!(dormant.iter(&world).count(), 12);
    assert!(entities_in_space(&mut world, interior).is_empty());
    // Un autre joueur au loin ne précharge rien en plus et ne gêne pas.
    streamer
        .set_source("autre", map, 0, Vec2::new(30.0, 30.0), None)
        .unwrap();
    streamer.update(&mut world, dt);

    // Entrer : immédiat (aucun écran de chargement).
    let spawn = streamer
        .enter_interior(&mut world, "joueur", "maison")
        .unwrap()
        .expect("intérieur pas prêt : il aurait fallu un écran de chargement");
    assert_eq!(spawn, [5005.0, 0.0, 5005.0]);
    assert_eq!(entities_in_space(&mut world, interior).len(), 12);
    assert_eq!(dormant.iter(&world).count(), 0);
    // Pendant qu'on est dedans, l'intérieur reste chargé et actif.
    for _ in 0..30 {
        streamer.update(&mut world, dt);
    }
    assert_eq!(entities_in_space(&mut world, interior).len(), 12);
    let png = render_preview(&streamer, map, 0, 512).unwrap();
    common::publish_capture("phase27_interieur.png", &png);

    // Sortir : retour devant la porte, l'intérieur redevient inactif.
    streamer.exit_interior(&mut world, "joueur").unwrap();
    assert_eq!(streamer.source("joueur").unwrap().position, door);
    assert!(entities_in_space(&mut world, interior).is_empty());
    // S'éloigner : l'intérieur est déchargé.
    streamer
        .set_source("joueur", map, 0, Vec2::new(20.0, 20.0), None)
        .unwrap();
    assert!(streamer.flush(&mut world, Duration::from_secs(10)));
    assert_eq!(
        streamer.cell_state(map, 0, CellKey::Interior(1)),
        CellState::Unloaded
    );
    let err = streamer
        .enter_interior(&mut world, "joueur", "grenier")
        .unwrap_err()
        .to_string();
    assert!(err.contains("intérieurs : maison"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn instances_are_isolated_copies() {
    let dir = common::temp_dir("instance");
    let path = build(&dir);
    let registry = common::registry();
    let mut world = common::world();
    let mut history = CommandHistory::default();
    let mut streamer = WorldStreamer::new(&registry, config());
    let map = streamer.open_map(&mut world, &path).unwrap();
    streamer
        .set_source("groupe_a", map, 0, Vec2::new(30.0, 30.0), None)
        .unwrap();
    streamer
        .set_source("groupe_b", map, 0, Vec2::new(40.0, 30.0), None)
        .unwrap();
    streamer
        .set_source("garde", map, 0, Vec2::new(150.0, 150.0), None)
        .unwrap();
    assert!(streamer.flush(&mut world, Duration::from_secs(10)));

    let a = streamer.create_instance(&mut world, map, "donjon").unwrap();
    let b = streamer.create_instance(&mut world, map, "donjon").unwrap();
    assert_ne!(a, b);
    let err = streamer
        .create_instance(&mut world, map, "crypte")
        .unwrap_err()
        .to_string();
    assert!(err.contains("modèles : donjon"), "{err}");
    streamer.enter_instance("groupe_a", a).unwrap();
    streamer.enter_instance("groupe_b", b).unwrap();
    assert!(streamer.flush(&mut world, Duration::from_secs(10)));
    let dungeon = streamer.map_id("donjon").unwrap();
    let space_a = Space {
        map: dungeon,
        instance: a,
        interior: 0,
    };
    let space_b = Space {
        map: dungeon,
        instance: b,
        interior: 0,
    };
    let in_a = entities_in_space(&mut world, space_a);
    let in_b = entities_in_space(&mut world, space_b);
    assert_eq!(in_a.len(), 40);
    assert_eq!(in_b.len(), 40);
    assert!(!space_a.sees(space_b));
    // IDs distincts, jamais ceux du modèle.
    let ids = |list: &[bevy_ecs::entity::Entity], world: &bevy_ecs::world::World| -> Vec<u64> {
        list.iter()
            .map(|e| world.get::<EntityId>(*e).unwrap().0)
            .collect()
    };
    let ids_a = ids(&in_a, &world);
    let ids_b = ids(&in_b, &world);
    assert!(ids_a.iter().all(|i| !ids_b.contains(i)));
    assert!(ids_a.iter().all(|i| !(50_000..50_040).contains(i)));

    // Modifier l'instance A ne touche pas B.
    let target = ids_a[0];
    history
        .execute(
            &mut world,
            &registry,
            CommandSource::Editor,
            Command::SetComponent {
                id: EntityId(target),
                name: "Name".into(),
                value: json!("coffre_ouvert"),
            },
        )
        .unwrap();
    let names =
        |list: &[bevy_ecs::entity::Entity], world: &bevy_ecs::world::World| -> Vec<String> {
            list.iter()
                .map(|e| world.get::<Name>(*e).unwrap().to_string())
                .collect()
        };
    assert!(names(&in_a, &world).contains(&"coffre_ouvert".to_owned()));
    assert!(!names(&in_b, &world).contains(&"coffre_ouvert".to_owned()));
    // Le monde ouvert continue d'exister à côté (plusieurs cartes par serveur), autour du
    // garde resté en ville.
    let town = entities_in_space(
        &mut world,
        Space {
            map,
            instance: 0,
            interior: 0,
        },
    );
    assert!(!town.is_empty());

    // Sortir : retour au point d'entrée ; l'instance A garde son état tant qu'elle existe.
    streamer.exit_instance("groupe_a").unwrap();
    assert_eq!(
        streamer.source("groupe_a").unwrap().position,
        Vec2::new(30.0, 30.0)
    );
    assert!(streamer.flush(&mut world, Duration::from_secs(10)));
    assert!(
        entities_in_space(&mut world, space_a).is_empty(),
        "instance vide : déchargée"
    );
    streamer.enter_instance("groupe_a", a).unwrap();
    assert!(streamer.flush(&mut world, Duration::from_secs(10)));
    let e = entity_by_id(&mut world, EntityId(target)).unwrap();
    assert_eq!(world.get::<Name>(e).unwrap().to_string(), "coffre_ouvert");

    // Détruire B : ses entités disparaissent, le groupe B revient en ville.
    streamer.destroy_instance(&mut world, b).unwrap();
    assert!(entities_in_space(&mut world, space_b).is_empty());
    assert_eq!(streamer.source("groupe_b").unwrap().instance, 0);
    assert_eq!(streamer.instances().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}
