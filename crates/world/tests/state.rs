//! L'état vit dans l'ECS et les fichiers, jamais perdu : IDs stables au rechargement,
//! modifications / suppressions / déplacements conservés au déchargement, entités créées en
//! jeu adoptées, réécriture des tuiles, contenu régénérable d'un chargeur d'extension.

#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use bevy_ecs::world::World;
use glam::Vec2;
use se_command::{Command, CommandHistory, CommandSource, EntityId, entity_by_id};
use se_core::{SceneEntity, SceneFile};
use se_ecs::{Name, Transform3d};
use se_world::{
    CellKey, CellState, CustomPiece, PartitionOptions, StreamingConfig, TileContentLoader,
    TileCoord, TileLoadRequest, TileMember, TilePiece, WorldStreamer, partition_scene,
};
use serde_json::json;

/// 4 tuiles de 100 m alignées en X, 5 entités chacune.
fn small_scene() -> SceneFile {
    let mut entities = Vec::new();
    for tile in 0..4 {
        for i in 0..5 {
            let x = tile as f32 * 100.0 + 10.0 + i as f32 * 15.0;
            entities.push(SceneEntity {
                id: None,
                components: serde_json::from_value(json!({
                    "Name": format!("caisse_{tile}_{i}"),
                    "Transform3d": { "translation": [x, 0.0, 50.0] }
                }))
                .unwrap(),
            });
        }
    }
    entities.push(SceneEntity {
        id: None,
        components: serde_json::from_value(json!({ "Name": "réglages" })).unwrap(),
    });
    SceneFile {
        version: 1,
        entities,
    }
}

fn config() -> StreamingConfig {
    StreamingConfig {
        load_radius: 40.0,
        unload_margin: 20.0,
        lookahead_secs: 0.0,
        ..StreamingConfig::default()
    }
}

fn goto(streamer: &mut WorldStreamer, world: &mut World, map: u32, x: f32) {
    streamer
        .set_source("cam", map, 0, Vec2::new(x, 50.0), None)
        .unwrap();
    assert!(streamer.flush(world, Duration::from_secs(10)));
}

fn name_of(world: &mut World, id: u64) -> Option<String> {
    let e = entity_by_id(world, EntityId(id)).ok()?;
    world.get::<Name>(e).map(|n| n.to_string())
}

#[test]
fn state_survives_unload_and_reload() {
    let dir = common::temp_dir("state");
    let partition = partition_scene(
        &small_scene(),
        &PartitionOptions {
            name: "rue".into(),
            tile_size: 100.0,
            first_id: 500,
            ..PartitionOptions::default()
        },
    )
    .unwrap();
    assert_eq!(partition.global_entities, 1);
    partition.write(&dir).unwrap();
    let path = dir.join("rue.seworld");

    let registry = common::registry();
    let mut world = common::world();
    let mut history = CommandHistory::default();
    let mut streamer = WorldStreamer::new(&registry, config());
    let map = streamer.open_map(&mut world, &path).unwrap();
    // L'allocateur ne redistribue jamais la plage de la carte.
    let fresh = world.resource_mut::<se_command::IdAllocator>().allocate();
    assert!(fresh.0 > 519, "{fresh}");

    goto(&mut streamer, &mut world, map, 20.0);
    assert_eq!(
        streamer.cell_state(map, 0, CellKey::Tile(TileCoord::new(0, 0))),
        CellState::Loaded
    );
    assert_eq!(
        streamer.cell_state(map, 0, CellKey::Tile(TileCoord::new(1, 0))),
        CellState::Unloaded
    );
    assert_eq!(streamer.loaded_entities(), 5);
    // IDs stables = WorldId (500..504 pour la tuile 0).
    assert_eq!(name_of(&mut world, 500).as_deref(), Some("caisse_0_0"));

    // Modifications par commandes (comme l'éditeur ou l'IA).
    let src = CommandSource::Editor;
    history
        .execute(
            &mut world,
            &registry,
            src.clone(),
            Command::SetComponent {
                id: EntityId(500),
                name: "Name".into(),
                value: json!("caisse_peinte"),
            },
        )
        .unwrap();
    history
        .execute(
            &mut world,
            &registry,
            src.clone(),
            Command::DeleteEntity { id: EntityId(501) },
        )
        .unwrap();
    history
        .execute(
            &mut world,
            &registry,
            src.clone(),
            Command::SetComponent {
                id: EntityId(502),
                name: "Transform3d".into(),
                value: json!({ "translation": [150.0, 0.0, 50.0] }),
            },
        )
        .unwrap();
    // Entité construite en jeu : adoptée par la tuile sous elle.
    let built = history
        .execute(
            &mut world,
            &registry,
            src,
            Command::CreateEntity {
                id: None,
                components: serde_json::from_value(json!({
                    "Name": "cabane",
                    "Transform3d": { "translation": [30.0, 0.0, 60.0] },
                    "WorldId": 0
                }))
                .unwrap(),
                scene_order: None,
            },
        )
        .unwrap()
        .entity
        .unwrap();
    streamer.update(&mut world, 0.016);
    let e = entity_by_id(&mut world, built).unwrap();
    assert!(
        world.get::<TileMember>(e).is_some(),
        "entité construite non adoptée"
    );

    // Partir loin : tuiles 0 et 1 déchargées.
    goto(&mut streamer, &mut world, map, 380.0);
    assert_eq!(
        streamer.cell_state(map, 0, CellKey::Tile(TileCoord::new(0, 0))),
        CellState::Unloaded
    );
    assert!(name_of(&mut world, 500).is_none());
    assert!(streamer.is_modified(map, 0, CellKey::Tile(TileCoord::new(0, 0))));
    assert!(streamer.is_modified(map, 0, CellKey::Tile(TileCoord::new(1, 0))));

    // Revenir : même ID, état modifié, suppression conservée, entité adoptée de retour.
    goto(&mut streamer, &mut world, map, 20.0);
    assert_eq!(name_of(&mut world, 500).as_deref(), Some("caisse_peinte"));
    assert!(
        name_of(&mut world, 501).is_none(),
        "l'entité supprimée est revenue"
    );
    assert!(
        name_of(&mut world, 502).is_none(),
        "l'entité déplacée est restée dans la tuile 0"
    );
    assert_eq!(name_of(&mut world, built.0).as_deref(), Some("cabane"));
    assert_eq!(name_of(&mut world, 503).as_deref(), Some("caisse_0_3"));

    // L'entité déplacée est dans la tuile 1, à sa nouvelle position.
    goto(&mut streamer, &mut world, map, 150.0);
    let moved = entity_by_id(&mut world, EntityId(502)).unwrap();
    assert_eq!(
        world.get::<Transform3d>(moved).unwrap().translation.x,
        150.0
    );

    // Réécriture des fichiers, puis un nouveau streamer relit le même état.
    let written = streamer.write_back(&mut world).unwrap();
    assert!(written >= 2, "{written}");
    let tile0 = std::fs::read_to_string(dir.join("tiles/0_0.sescene")).unwrap();
    assert!(
        tile0.contains("caisse_peinte") && tile0.contains("cabane"),
        "{tile0}"
    );
    assert!(!tile0.contains("caisse_0_1"), "{tile0}");

    let mut world2 = common::world();
    let mut streamer2 = WorldStreamer::new(&registry, config());
    let map2 = streamer2.open_map(&mut world2, &path).unwrap();
    goto(&mut streamer2, &mut world2, map2, 20.0);
    assert_eq!(name_of(&mut world2, 500).as_deref(), Some("caisse_peinte"));
    assert_eq!(name_of(&mut world2, built.0).as_deref(), Some("cabane"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Faux « terrain » : un morceau régénérable par tuile, préparé en arrière-plan.
struct FakeTerrain;

struct Chunk {
    tile: TileCoord,
}

impl CustomPiece for Chunk {
    fn spawn(self: Box<Self>, world: &mut World) -> Result<Vec<bevy_ecs::entity::Entity>, String> {
        let e = world.spawn(Name::new(format!(
            "terrain_{}_{}",
            self.tile.x, self.tile.z
        )));
        Ok(vec![e.id()])
    }
}

impl TileContentLoader for FakeTerrain {
    fn name(&self) -> &str {
        "terrain_test"
    }

    fn load(&self, request: &TileLoadRequest<'_>) -> Result<Vec<TilePiece>, String> {
        match request.cell {
            CellKey::Tile(tile) => Ok(vec![
                TilePiece::Custom(Box::new(Chunk { tile })),
                // Entité sans WorldId : régénérable aussi.
                TilePiece::Entity(
                    serde_json::from_value(json!({
                        "Name": "herbe",
                        "Transform3d": { "translation": [request.bounds.unwrap().0.x + 1.0, 0.0, 1.0] }
                    }))
                    .unwrap(),
                ),
            ]),
            CellKey::Interior(_) => Ok(Vec::new()),
        }
    }
}

#[test]
fn extension_loader_content_is_regenerated_not_saved() {
    let dir = common::temp_dir("loader");
    partition_scene(
        &small_scene(),
        &PartitionOptions {
            name: "rue".into(),
            tile_size: 100.0,
            ..PartitionOptions::default()
        },
    )
    .unwrap()
    .write(&dir)
    .unwrap();
    let registry = common::registry();
    let mut world = common::world();
    let mut streamer = WorldStreamer::new(&registry, config());
    streamer.add_loader(Arc::new(FakeTerrain));
    assert_eq!(streamer.loader_names(), ["terrain_test"]);
    let map = streamer
        .open_map(&mut world, &dir.join("rue.seworld"))
        .unwrap();
    goto(&mut streamer, &mut world, map, 20.0);
    let count = |world: &mut World, prefix: &str| {
        let mut q = world.query::<&Name>();
        q.iter(world)
            .filter(|n| n.to_string().starts_with(prefix))
            .count()
    };
    assert_eq!(count(&mut world, "terrain_0_0"), 1);
    assert_eq!(count(&mut world, "herbe"), 1);
    assert_eq!(streamer.loaded_entities(), 7);
    goto(&mut streamer, &mut world, map, 380.0);
    goto(&mut streamer, &mut world, map, 20.0);
    assert_eq!(
        count(&mut world, "terrain_0_0"),
        1,
        "terrain dupliqué ou perdu"
    );
    assert_eq!(count(&mut world, "herbe"), 1);
    assert!(!streamer.is_modified(map, 0, CellKey::Tile(TileCoord::new(0, 0))));
    assert!(streamer.errors().is_empty(), "{:?}", streamer.errors());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn readable_errors() {
    let dir = common::temp_dir("errors");
    let registry = common::registry();
    let mut world = common::world();
    let mut streamer = WorldStreamer::new(&registry, config());
    let err = streamer
        .open_map(&mut world, &dir.join("absent.seworld"))
        .unwrap_err()
        .to_string();
    assert!(err.contains("impossible de lire"), "{err}");
    let err = streamer
        .set_source("cam", 9, 0, Vec2::ZERO, None)
        .unwrap_err()
        .to_string();
    assert!(err.contains("introuvable"), "{err}");
    let err = streamer.map_id("lune").unwrap_err().to_string();
    assert_eq!(err, "carte « lune » introuvable ; cartes ouvertes : aucun");
    let _ = std::fs::remove_dir_all(&dir);
}
