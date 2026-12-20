//! Phase 25 : l'IA construit une scène 2D avancée uniquement par MCP — tilemap peinte avec
//! auto-tiling, import Tiled, normal map, options pixel art, lumière — et tout s'annule.

#![allow(clippy::unwrap_used)]

use se_command::{CommandHistory, entity_by_id};
use se_core::Engine;
use se_ecs::{SpriteNormal, Tilemap};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

struct Harness {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: std::path::PathBuf,
}

impl Harness {
    fn new(name: &str) -> Self {
        let assets = std::env::temp_dir().join(format!("se_2d_mcp_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(assets.join("2d")).unwrap();
        // Tileset 8×3 tuiles de 16 px, chaque tuile d'une couleur différente.
        let tileset = image::RgbaImage::from_fn(128, 48, |x, y| {
            let i = (y / 16) * 8 + x / 16;
            image::Rgba([(i * 10) as u8, 100, 200 - (i * 5) as u8, 255])
        });
        tileset.save(assets.join("2d/tiles.png")).unwrap();
        let hero = image::RgbaImage::from_fn(8, 8, |x, y| {
            if (2..6).contains(&x) && (1..7).contains(&y) {
                image::Rgba([200, 40, 50, 255])
            } else {
                image::Rgba([0, 0, 0, 0])
            }
        });
        hero.save(assets.join("2d/heros.png")).unwrap();
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, mut rx) = McpRequest::new("claude-code", tool, args);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.assets,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.try_recv().unwrap()
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        let content = self
            .call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"));
        content
            .iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => serde_json::from_str(t).ok(),
                _ => None,
            })
            .unwrap_or(Value::Null)
    }

    fn tilemap(&mut self, id: u64) -> Tilemap {
        let e = entity_by_id(&mut self.engine.world, se_command::EntityId(id)).unwrap();
        self.engine.world.get::<Tilemap>(e).unwrap().clone()
    }
}

#[test]
fn ai_builds_a_lit_tilemap_scene_by_mcp() {
    let mut h = Harness::new("scene");
    let created = h.ok(
        "tilemap_create",
        json!({
            "width": 6, "height": 5, "tileset": "2d/tiles.png", "fill": 0,
            "occludes_light": false, "name": "donjon",
            "autotile": [{"terrain": 1, "layout": "simple16", "first_tile": 8}]
        }),
    );
    let id = created["id"].as_u64().unwrap();
    let map = h.tilemap(id);
    assert_eq!(map.columns, 8, "colonnes déduites de la largeur du PNG");
    assert!(map.tiles.iter().all(|t| *t == 1));

    // Un mur 4×3 peint en terrain : chaque cellule prend la variante de ses voisins.
    let painted = h.ok(
        "tilemap_paint",
        json!({"id": id, "rect": {"x": 1, "y": 1, "w": 4, "h": 3}, "terrain": 1}),
    );
    assert_eq!(painted["changed"], 12);
    let map = h.tilemap(id);
    let at = |x: u32, y: u32| map.tiles[(y * map.width + x) as usize];
    assert_ne!(at(1, 1), at(2, 2), "coin ≠ centre");
    assert_eq!(at(2, 2), 8 + 15 + 1, "centre entouré : masque 15");
    assert_eq!(at(0, 0), 1, "hors terrain : tuile d'origine");

    let info = h.ok(
        "tilemap_info",
        json!({"id": id, "point": [2.5, 3.5], "cell": [5, 4]}),
    );
    assert_eq!(info["cell_at_point"], json!([2, 3]));
    assert_eq!(info["cell_center_m"], json!([5.5, 4.5]));

    // Erreurs lisibles.
    let err = h
        .call(
            "tilemap_paint",
            json!({"id": id, "cells": [[9, 9]], "tile": 2}),
        )
        .unwrap_err();
    assert!(err.contains("9"), "{err}");
    let err = h
        .call(
            "tilemap_create",
            json!({"width": 2, "height": 2, "tileset": "2d/absent.png"}),
        )
        .unwrap_err();
    assert!(err.contains("absent.png"), "{err}");

    // Héros éclairé avec normal map générée, lumière posée par create_entity.
    let hero = h.ok(
        "create_entity",
        json!({"components": {"Sprite": {"image": "2d/heros.png"}, "Transform": {"translation": [3, 3]}}}),
    )["id"]
        .as_u64()
        .unwrap();
    let normal = h.ok(
        "sprite_normal_map",
        json!({"image": "2d/heros.png", "id": hero}),
    );
    assert_eq!(normal["output"], "2d/heros_normal.png");
    assert!(h.assets.join("2d/heros_normal.png").exists());
    let e = entity_by_id(&mut h.engine.world, se_command::EntityId(hero)).unwrap();
    assert_eq!(
        h.engine.world.get::<SpriteNormal>(e).unwrap().image,
        "2d/heros_normal.png"
    );
    h.ok(
        "create_entity",
        json!({"components": {"Light2d": {"radius": 6, "kind": "spot", "angle": 45}, "Transform": {"translation": [1, 1]}, "Lighting2d": {}}}),
    );

    // Options pixel art cuites dans un PNG : contour → +2 px, palette swap appliqué.
    let baked = h.ok(
        "sprite_bake_style",
        json!({"image": "2d/heros.png", "output": "2d/heros_bleu.png",
               "palette_swap": {"#c82832": "#2850c8"}, "outline": "#000000"}),
    );
    assert_eq!(baked["size"], json!([10, 10]));
    let img = image::open(h.assets.join("2d/heros_bleu.png"))
        .unwrap()
        .into_rgba8();
    assert_eq!(img.get_pixel(4, 4).0, [40, 80, 200, 255]);
    let err = h
        .call(
            "sprite_bake_style",
            json!({"image": "2d/heros.png", "output": "2d/heros_bleu.png"}),
        )
        .unwrap_err();
    assert!(err.contains("confirm"), "{err}");

    // Tout s'annule : PNG, composants, peinture, tilemap.
    for _ in 0..5 {
        h.ok("undo", json!({}));
    }
    assert!(!h.assets.join("2d/heros_bleu.png").exists());
    assert!(!h.assets.join("2d/heros_normal.png").exists());
    assert!(
        h.tilemap(id).tiles.iter().all(|t| *t == 1),
        "peinture annulée"
    );
    h.ok("undo", json!({}));
    assert!(entity_by_id(&mut h.engine.world, se_command::EntityId(id)).is_err());
}

#[test]
fn ai_imports_a_tiled_map() {
    let mut h = Harness::new("tmx");
    let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tilemap/tests/data");
    std::fs::create_dir_all(h.assets.join("cartes/tiles")).unwrap();
    for f in ["village.tmx", "village.tsx"] {
        std::fs::copy(data.join(f), h.assets.join("cartes").join(f)).unwrap();
    }
    let out = h.ok("tilemap_import_tmx", json!({"path": "cartes/village.tmx"}));
    let ids: Vec<u64> = serde_json::from_value(out["ids"].clone()).unwrap();
    assert!(ids.len() >= 2, "{out}");
    let map = h.tilemap(ids[0]);
    assert_eq!(map.tileset, "cartes/tiles/village.png");
    assert_eq!((map.width, map.height), (4, 3));
    h.ok("undo", json!({}));
    assert!(entity_by_id(&mut h.engine.world, se_command::EntityId(ids[0])).is_err());
    let err = h
        .call("tilemap_import_tmx", json!({"path": "../hors.tmx"}))
        .unwrap_err();
    assert!(err.contains("refusé"), "{err}");
}

#[test]
fn twod_tools_are_listed_and_grouped() {
    let names: Vec<&str> = se_mcp::tool_defs().iter().map(|t| t.name).collect();
    for tool in [
        "tilemap_create",
        "tilemap_paint",
        "tilemap_import_tmx",
        "tilemap_info",
        "sprite_normal_map",
        "sprite_bake_style",
    ] {
        assert!(names.contains(&tool), "{tool} absent");
    }
}
