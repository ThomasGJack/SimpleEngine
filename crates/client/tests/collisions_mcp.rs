//! `physics_show` : les formes de collision par-dessus les modèles, vues sur des captures. La
//! forme d'une voiture ne dépasse pas de son dessin.
//!
//! `SE_CAPTURES=<dossier>` garde les images ; `SE_MODELES=<fichier .glb>` montre une autre voiture.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use glam::{DVec3, Vec3Swizzles};
use se_command::{CommandHistory, EntityId, entity_by_id};
use se_core::Engine;
use se_ecs::{Model3d, Transform3d};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::{ImageData, TextureFilter};
use serde_json::{Value, json};

struct Rig {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
    capturer: Capturer,
    png: Vec<u8>,
}

impl Rig {
    fn new() -> Self {
        let assets = std::env::temp_dir().join(format!("se_collisions_{}", std::process::id()));
        std::fs::create_dir_all(&assets).unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        se_race::install(&mut engine).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(assets.clone(), TextureFilter::Linear),
            assets,
            png: Vec::new(),
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Value {
        let (request, mut rx) = McpRequest::new("test", tool, args);
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, r: &se_mcp::ScreenshotRequest| capturer.capture(engine, r);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.assets,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        let content = rx
            .try_recv()
            .unwrap()
            .unwrap_or_else(|e| panic!("{tool} : {e}"));
        let mut out = Value::Null;
        for c in content {
            match c {
                ToolContent::Text(t) => out = serde_json::from_str(&t).unwrap_or(Value::Null),
                ToolContent::Json(v) => out = v,
                ToolContent::Png(p) => self.png = p,
            }
        }
        out
    }

    fn shot(&mut self, name: &str, eye: DVec3, look_at: DVec3) -> ImageData {
        let (eye, look_at) = (eye.to_array(), look_at.to_array());
        self.call(
            "screenshot",
            json!({ "eye": eye, "look_at": look_at, "width": 960, "height": 540 }),
        );
        if let Ok(folder) = std::env::var("SE_CAPTURES") {
            std::fs::write(PathBuf::from(folder).join(format!("{name}.png")), &self.png).unwrap();
        }
        ImageData::from_png_bytes(&self.png, name).unwrap()
    }
}

/// Pixels qui ont nettement changé d'une image à l'autre.
fn changed(a: &ImageData, b: &ImageData) -> usize {
    let pixels = (0..a.height()).flat_map(|y| (0..a.width()).map(move |x| (x, y)));
    pixels
        .filter(|&(x, y)| {
            let (p, q) = (a.pixel(x, y).unwrap(), b.pixel(x, y).unwrap());
            (0..3).any(|k| p[k].abs_diff(q[k]) > 25)
        })
        .count()
}

#[test]
fn collisions_are_drawn_over_the_models() {
    let mut rig = Rig::new();
    let car = rig.call(
        "vehicle_spawn",
        json!({ "preset": "berline", "position": [0, 0, 0], "name": "voiture" }),
    );
    let id = EntityId(car["id"].as_u64().unwrap());
    rig.call(
        "create_entity",
        json!({ "name": "caisse", "components": {
            "Transform3d": { "translation": [3.0, 0.5, 0.0] },
            "Model3d": { "model": "@cube" },
            "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } }
        } }),
    );
    let entity = entity_by_id(&mut rig.engine.world, id).unwrap();
    if let Ok(model) = std::env::var("SE_MODELES") {
        rig.engine.world.get_mut::<Model3d>(entity).unwrap().model = model;
    }
    for _ in 0..40 {
        rig.engine.tick();
    }
    let at = rig
        .engine
        .world
        .get::<Transform3d>(entity)
        .unwrap()
        .position();
    for (name, eye) in [
        ("avant", DVec3::new(3.2, 1.6, -4.2)),
        ("cote", DVec3::new(-5.0, 1.0, 0.0)),
        ("dessus", DVec3::new(0.1, 6.0, 0.1)),
    ] {
        let shot = |rig: &mut Rig, on: bool| {
            rig.call("physics_show", json!({ "on": on }));
            rig.shot(&format!("{name}-{on}"), at + eye, at + DVec3::Y * 0.6)
        };
        let before = shot(&mut rig, false);
        let shown = shot(&mut rig, true);
        let after = shot(&mut rig, false);
        let seen = changed(&before, &shown);
        println!("{name} : {seen} pixels");
        assert!(seen > 4000, "{name} : {seen} pixels");
        assert!(changed(&before, &after) < 200, "{name} : il en reste");
    }
    let out = rig.call("physics_show", json!({}));
    assert_eq!(out["on"], true);
    let _ = std::fs::remove_dir_all(&rig.assets);
}

#[test]
fn race_scenery_shows_its_walls() {
    let mut rig = Rig::new();
    rig.call(
        "race_create",
        json!({ "description": "un jeu de course avec 4 voitures en ville" }),
    );
    for _ in 0..3 {
        rig.engine.tick();
    }
    let ground = se_race::systems::race_world(&mut rig.engine.world).unwrap();
    let start = &ground.track.samples[0];
    let at = ground.track.origin + start.position.as_dvec3();
    let back = se_ecs::Transform3d::IDENTITY.position() + start.dir.extend(0.0).xzy().as_dvec3();
    let before = rig.shot(
        "course-false",
        at - back * 14.0 + DVec3::Y * 7.0,
        at + back * 12.0,
    );
    rig.call("physics_show", json!({ "on": true }));
    let shown = rig.shot(
        "course-true",
        at - back * 14.0 + DVec3::Y * 7.0,
        at + back * 12.0,
    );
    let seen = changed(&before, &shown);
    println!("course : {seen} pixels");
    assert!(seen > 4000, "{seen} pixels");
    let _ = std::fs::remove_dir_all(&rig.assets);
}
