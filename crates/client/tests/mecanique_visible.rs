//! Mécanique visible (phase 183) : toute voiture du catalogue a son moteur sous le capot, et une
//! phrase suffit à le montrer par MCP.
//!
//! Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`. `SE_SHOT_DIR=dossier` enregistre les images.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::{ImageData, TextureFilter};
use se_vehicle::PRESETS;
use serde_json::{Value, json};

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
    root: PathBuf,
}

impl Session {
    fn new(name: &str) -> Option<Self> {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics_components(&mut engine.registry).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_physics::install_physics3d(&mut engine, se_physics::Physics3dConfig::default()).unwrap();
        se_vehicle::install(&mut engine).unwrap();
        let root = std::env::temp_dir().join(format!("se_mecanique_{name}_{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut s = Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: false },
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Linear),
            root,
        };
        if let Err(e) = s.call("screenshot", json!({ "width": 64, "height": 64 })) {
            assert!(
                std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"),
                "GPU requis (SE_REQUIRE_GPU=1) : {e}"
            );
            eprintln!("rendu ignoré : {e}");
            return None;
        }
        s.json(
            "create_entity",
            json!({ "components": {
            "Environment": { "time_of_day": 10.5, "weather": "cloudy" } } }),
        );
        s.json(
            "create_entity",
            json!({ "components": {
            "Name": "sol",
            "Transform3d": { "translation": [0, -0.5, 0], "scale": [200, 1, 200] },
            "Model3d": { "model": "@cube", "tint": [0.3, 0.32, 0.32, 1] },
            "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } },
            "RigidBody3d": { "kind": "fixed" } } }),
        );
        Some(s)
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, req: &ScreenshotRequest| capturer.capture(engine, req);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.root,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.blocking_recv().unwrap()
    }

    fn json(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
            .into_iter()
            .find_map(|c| match c {
                ToolContent::Json(v) => Some(v),
                ToolContent::Text(t) => serde_json::from_str(&t).ok(),
                ToolContent::Png(_) => None,
            })
            .unwrap_or_default()
    }

    fn shot(&mut self, name: &str, eye: [f32; 3], at: [f32; 3]) -> ImageData {
        let args = json!({ "width": 480, "height": 270, "eye": eye, "look_at": at });
        let png = self.call("screenshot", args).unwrap().into_iter();
        let png = png
            .filter_map(|c| match c {
                ToolContent::Png(bytes) => Some(bytes),
                _ => None,
            })
            .next()
            .unwrap();
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), &png).unwrap();
        }
        ImageData::from_png_bytes(&png, name).unwrap()
    }
}

/// Part des pixels qui changent nettement entre deux images.
fn change(a: &ImageData, b: &ImageData) -> f32 {
    let far = |(p, q): (&[u8; 4], &[u8; 4])| (0..3).any(|k| p[k].abs_diff(q[k]) > 24);
    let (a, b) = (a.rgba().as_chunks::<4>().0, b.rgba().as_chunks::<4>().0);
    let n = a.len();
    a.iter().zip(b).filter(|p| far(*p)).count() as f32 / n as f32
}

/// Part des pixels rouges et sombres : le couvre-culasse, ou les spires d'un moteur électrique.
fn painted(image: &ImageData, is: impl Fn([u8; 4]) -> bool) -> f32 {
    let pixels = image.rgba().as_chunks::<4>().0;
    pixels.iter().filter(|p| is(**p)).count() as f32 / pixels.len() as f32
}

#[test]
fn one_sentence_shows_the_engine_apart_in_third() {
    let Some(mut s) = Session::new("phrase") else {
        return;
    };
    let car = s.json(
        "vehicle_spawn",
        json!({ "preset": "propulsion", "position": [0, 0, 0] }),
    );
    let id = car["id"].clone();
    s.engine.run_ticks(20);
    let (eye, at) = ([2.6, 1.7, -3.4], [0.0, 0.6, -1.2]);
    let shut = s.shot("fermee", eye, at);
    // « Montre le moteur de cette voiture en vue éclatée, puis passe la troisième au ralenti. »
    s.json(
        "vehicle_mechanics",
        json!({ "id": id, "view": "exploded", "focus": "engine" }),
    );
    s.engine.run_ticks(30);
    let apart = s.shot("eclatee", eye, at);
    assert!(change(&shut, &apart) > 0.15, "{}", change(&shut, &apart));
    let seen = s.json("vehicle_mechanics", json!({
        "id": id, "view": "section", "focus": "gearbox", "flow": true, "gear": 3, "slow_motion": 0.05 }));
    assert_eq!(seen["view"]["focus"], "gearbox");
    s.engine.run_ticks(40);
    let (eye, at) = ([0.5, 0.62, -0.72], [0.0, 0.42, -0.72]);
    let first = s.shot("troisieme", eye, at);
    // Le trajet du couple est allumé, et la boîte tourne au ralenti, sans conducteur.
    let orange = |p: [u8; 4]| p[0] > 150 && p[1] < p[0] / 2 + 30 && p[2] < 80;
    assert!(
        painted(&first, orange) > 0.004,
        "{}",
        painted(&first, orange)
    );
    let read = s.json("vehicle_mechanics", json!({ "id": id, "parts": "gearbox" }));
    assert_eq!(read["gearbox"]["gear"], 3);
    let (crank, output) = (&read["rpm"]["crankshaft"], &read["rpm"]["output"]);
    let ratio = crank.as_f64().unwrap() / output.as_f64().unwrap();
    assert!((ratio / 1.37 - 1.0).abs() < 0.01, "{crank} / {output}");
    s.engine.run_ticks(6);
    let later = s.shot("troisieme_plus_tard", eye, at);
    assert!(change(&first, &later) > 0.002, "{}", change(&first, &later));
    // Démonter le vilebrequin arrête tout ; annuler remet la voiture.
    s.json(
        "vehicle_mechanics",
        json!({ "id": id, "remove": "crankshaft" }),
    );
    s.engine.run_ticks(40);
    let read = s.json("vehicle_mechanics", json!({ "id": id }));
    assert_eq!(read["health"]["running"], false);
    s.json("undo", json!({}));
    s.engine.run_ticks(40);
    let read = s.json("vehicle_mechanics", json!({ "id": id }));
    assert_eq!(read["health"]["running"], true);
}

#[test]
fn every_ready_made_car_has_an_engine_under_its_hood() {
    let Some(mut s) = Session::new("catalogue") else {
        return;
    };
    for (i, (name, _)) in PRESETS.iter().enumerate() {
        let x = i as f32 * 12.0;
        let car = s.json(
            "vehicle_spawn",
            json!({ "preset": name, "position": [x, 0, 0] }),
        );
        let id = car["id"].clone();
        let read = s.json("vehicle_mechanics", json!({ "id": id }));
        let truck = *name == "camion";
        // Rien à assembler : le capot s'ouvre, ou la cabine d'un camion devient transparente.
        let view = if truck { "transparent" } else { "hood" };
        s.json("vehicle_mechanics", json!({ "id": id, "view": view }));
        s.engine.run_ticks(4);
        let (eye, at) = ([x + 0.5, 2.1, -2.7], [x, 0.6, -1.4]);
        let with = s.shot(&format!("capot_{name}"), eye, at);
        // Ce qu'on voit d'en haut ; l'intérieur reste caché.
        let big = [
            "block",
            "head",
            "rocker",
            "case",
            "sump",
            "intake",
            "accessories",
            "turbo",
            "pulley",
            "stator",
            "crank",
            "flywheel",
            "belt",
            "fan",
        ];
        let block: Vec<Value> = (read["part_names"]["engine"].as_array().unwrap().iter())
            .filter(|n| big.iter().any(|b| n.as_str().unwrap().contains(b)))
            .cloned()
            .collect();
        s.json("vehicle_mechanics", json!({ "id": id, "remove": block }));
        s.engine.run_ticks(1);
        let without = s.shot(&format!("vide_{name}"), eye, at);
        let engine = change(&with, &without);
        println!(
            "{name} : {}, {:.1} % de l'image",
            read["engine"]["type"],
            engine * 100.0
        );
        assert!(engine > 0.004, "{name} : rien sous le capot ({engine})");
    }
}
