//! Animaux de la phase 199 en images : une phrase pose la scène, un promeneur s'approche, et la
//! caméra suit le premier groupe.
//!
//! `cargo run --release -p client --example animaux -- <dossier> "<phrase>" [secondes] [avance]`
//! écrit une image PNG par tick (20 par seconde), après `avance` secondes sans image.
//! `SE_LARGEUR` règle la largeur (1280 par défaut).
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use glam::Vec3;
use se_command::{CommandHistory, EntityId};
use se_core::Engine;
use se_ecs::{HerdMember, Transform3d};
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::TextureFilter;
use serde_json::{Value, json};

struct Scene {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    root: PathBuf,
}

impl Scene {
    /// Même chemin qu'une IA connectée au moteur.
    fn call(&mut self, tool: &str, args: Value) -> Value {
        let (request, reply) = McpRequest::new("film", tool, args);
        let root = self.root.clone();
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &root,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        let parts = reply.blocking_recv().unwrap().unwrap();
        let text = parts.iter().find_map(|part| match part {
            ToolContent::Text(text) => serde_json::from_str::<Value>(text).ok(),
            _ => None,
        });
        let value = text.unwrap_or_default();
        value.get("result").cloned().unwrap_or(value)
    }

    /// Milieu du groupe `herd`.
    fn middle(&mut self, herd: u64) -> Option<Vec3> {
        let mut members = self.engine.world.query::<(&HerdMember, &Transform3d)>();
        let places: Vec<Vec3> = members
            .iter(&self.engine.world)
            .filter(|(member, _)| member.herd == herd)
            .map(|(_, place)| place.translation)
            .collect();
        (!places.is_empty()).then(|| places.iter().sum::<Vec3>() / places.len() as f32)
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().unwrap_or_else(|| "target/images".to_owned()));
    let phrase =
        (args.next()).unwrap_or_else(|| "un troupeau de cerfs à l'orée du bois".to_owned());
    let mut number = |or: f32| args.next().and_then(|s| s.parse().ok()).unwrap_or(or);
    let (seconds, skipped) = (number(10.0), number(2.0));
    let width: u32 = (std::env::var("SE_LARGEUR").ok())
        .and_then(|w| w.parse().ok())
        .unwrap_or(1280);
    std::fs::create_dir_all(&out).unwrap();

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::install_physics3d(&mut engine, se_physics::Physics3dConfig::default()).unwrap();
    se_anim::install_anim(&mut engine, &root, true).unwrap();
    let config = se_gameplay::GameplayConfig::new(root.join("resources"));
    let errors = se_gameplay::install(&mut engine, config).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    se_liquid::install_liquids(&mut engine);
    se_heat::install_heat(&mut engine);
    se_script::register_script_component(&mut engine.registry).unwrap();
    let mut scene = Scene {
        engine,
        history: CommandHistory::default(),
        run: RunState { paused: true },
        log: McpLog::default(),
        root: root.clone(),
    };
    scene.call("set_render_quality", json!({"quality": "low"}));
    let ground = json!({
        "Name": "sol",
        "Model3d": {"model": "@plan"},
        "Material3d": {"base_color": [0.075, 0.09, 0.03, 1.0], "roughness": 0.95},
        "Transform3d": {"translation": [0, 0, 0], "scale": [3000, 1, 3000]}
    });
    scene.call("create_entity", json!({ "components": ground }));
    scene.call("set_time_of_day", json!({"hour": 9, "day_length": 0}));
    let made = scene.call("animals_scene", json!({"phrase": phrase, "hunted": true}));
    println!("{made}");
    let herd = made["groups"][0]["entity"].as_u64().unwrap();
    let flying = made["groups"][0]["kind"] == "flock";
    let axis = |i: usize| made["groups"][0]["position"][i].as_f64().unwrap_or(0.0) as f32;
    let start = Vec3::new(axis(0), 0.0, axis(2));
    let far = Vec3::new(0.0, 0.0, 40.0);
    let walker = json!({
        "Player": {"name": "Ana"},
        "Transform3d": {"translation": (start + far).to_array()}
    });
    let walker = scene.call("create_entity", json!({ "components": walker }));
    let walker = EntityId(walker["id"].as_u64().unwrap());
    // Le promeneur avance au pas vers le groupe.
    let step = |scene: &mut Scene| {
        let entity = se_gameplay::find_entity(&mut scene.engine.world, walker).unwrap();
        if let Some(mut place) = scene.engine.world.get_mut::<Transform3d>(entity) {
            place.translation.z -= 1.4 / 20.0;
        }
        scene.engine.tick();
    };
    for _ in 0..(skipped * 20.0) as usize {
        step(&mut scene);
    }

    let mut capturer = Capturer::new(root, TextureFilter::Linear);
    let mut look = scene.middle(herd).unwrap_or(Vec3::new(0.0, 45.0, 0.0));
    for frame in 0..(seconds * 20.0) as usize {
        step(&mut scene);
        if let Some(middle) = scene.middle(herd) {
            look = look.lerp(middle, 0.12);
        }
        let eye = if flying {
            Vec3::new(0.0, 2.0, 110.0)
        } else {
            look + Vec3::new(12.0, 2.6, 9.0)
        };
        let request = ScreenshotRequest {
            width,
            height: width * 9 / 16,
            center: None,
            view_height: None,
            eye: Some(eye.to_array()),
            look_at: Some((look + Vec3::Y * 0.6).to_array()),
        };
        let png = capturer.capture(&mut scene.engine, &request).unwrap();
        std::fs::write(out.join(format!("f{frame:04}.png")), png).unwrap();
    }
}
