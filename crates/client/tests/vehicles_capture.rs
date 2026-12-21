//! Phase 30 : l'IA crée par MCP une voiture, une moto, un bateau sur un lac, un avion en vol
//! et un cheval monté, les fait rouler quelques ticks puis en fait une capture d'écran.
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
//! `SE_SHOT_DIR=dossier` enregistre les captures.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use glam::Vec2;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::{ImageData, TextureFilter};
use se_vehicle::{GroundResource, Lake, SimpleGround};
use serde_json::{Value, json};

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

/// Sol de démonstration : plat, avec un lac à l'est.
const GROUND_MODEL: &str = "models/vehicles/terrain_lac.glb";

fn ground() -> SimpleGround {
    SimpleGround::flat().with_lake(Lake {
        min: Vec2::new(6.0, -30.0),
        max: Vec2::new(40.0, 10.0),
        level: 0.0,
        depth: 2.0,
    })
}

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
}

impl Session {
    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let assets = assets();
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, req: &ScreenshotRequest| capturer.capture(engine, req);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &assets,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.blocking_recv().unwrap()
    }

    fn json(&mut self, tool: &str, args: Value) -> Value {
        let out = self.call(tool, args).unwrap();
        out.iter()
            .find_map(|c| match c {
                ToolContent::Json(v) => Some(v.clone()),
                ToolContent::Text(t) => serde_json::from_str(t).ok(),
                ToolContent::Png(_) => None,
            })
            .unwrap()
    }
}

#[test]
fn ai_spawns_vehicles_and_takes_a_screenshot() {
    let root = assets();
    // Sol (modèle généré depuis le même `Ground` que la physique), versionné dans les assets.
    let ground_path = root.join(GROUND_MODEL);
    if !ground_path.exists() {
        std::fs::create_dir_all(ground_path.parent().unwrap()).unwrap();
        let glb = se_vehicle::models::ground_glb(&ground(), [-40.0, -50.0], [50.0, 30.0], 45);
        std::fs::write(&ground_path, glb).unwrap();
    }
    let mut session = Session {
        engine: Engine::new(20.0).unwrap(),
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        capturer: Capturer::new(root.clone(), TextureFilter::Linear),
    };
    session
        .engine
        .world
        .insert_resource(GroundResource::new(ground()));
    session.json(
        "create_entity",
        json!({"components": {"Name": "sol", "Model3d": {"model": GROUND_MODEL},
               "Transform3d": {"translation": [0, 0, 0]}}}),
    );

    // L'IA crée la flotte.
    let mut ids = Vec::new();
    for (kind, pos, yaw) in [
        ("car", [-12.0, 0.0, 10.0], 20.0),
        ("car", [-3.0, 0.0, 12.0], -15.0),
        ("moto", [-6.0, 0.0, -2.0], 10.0),
        ("boat", [20.0, 0.0, -6.0], 60.0),
        ("plane", [26.0, 14.0, -36.0], 95.0),
        ("horse", [-1.0, 0.0, 2.0], -30.0),
    ] {
        let out = session.json(
            "vehicle_spawn",
            json!({"kind": kind, "position": pos, "yaw": yaw}),
        );
        ids.push(out["id"].as_u64().unwrap());
    }
    // Un cavalier sur le cheval, une conductrice dans la première voiture.
    for (vehicle, name) in [(ids[5], "cavalier"), (ids[0], "conductrice")] {
        let rider = session.json(
            "create_entity",
            json!({"components": {"Name": name, "Model3d": {"model": "models/personnage.glb"},
                   "Transform3d": {"translation": [0, 0, 0]}}}),
        );
        let out = session.json(
            "vehicle_enter",
            json!({"id": vehicle, "passenger": rider["id"]}),
        );
        assert_eq!(out["seat"], 0, "{out}");
    }
    // Ils roulent : moto penchée dans un virage, bateau qui déjauge, voiture qui accélère.
    session.json(
        "vehicle_drive",
        json!({"id": ids[2], "throttle": 1, "steer": -1}),
    );
    session.json("vehicle_drive", json!({"id": ids[3], "throttle": 1}));
    session.json("vehicle_drive", json!({"id": ids[0], "throttle": 1}));
    session.json(
        "vehicle_drive",
        json!({"id": ids[5], "throttle": 1, "buttons": ["sprint"]}),
    );
    session.json(
        "vehicle_drive",
        json!({"id": ids[4], "buttons": ["throttle_up"]}),
    );
    session.call("pause", json!({})).unwrap();
    session.call("step", json!({"n": 12})).unwrap();
    let status = session.json("vehicle_status", json!({}));
    println!("{}", serde_json::to_string_pretty(&status).unwrap());
    assert_eq!(status["total"], 6);
    let moto = &status["vehicles"][2];
    assert!(moto["roll_deg"].as_f64().unwrap().abs() > 5.0, "{moto}");
    assert!(
        status["vehicles"][3]["flags"]
            .to_string()
            .contains("in_water")
    );
    assert!(status["vehicles"][4]["altitude"].as_f64().unwrap() > 10.0);

    let reply = match session.call(
        "screenshot",
        json!({"width": 1280, "height": 720, "eye": [-24.0, 8.0, 30.0], "look_at": [2.0, 5.0, -10.0]}),
    ) {
        Ok(reply) => reply,
        Err(err) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {err}");
            return;
        }
        Err(err) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {err}"),
    };
    let png = reply
        .into_iter()
        .find_map(|c| match c {
            ToolContent::Png(bytes) => Some(bytes),
            _ => None,
        })
        .unwrap();
    let image = ImageData::from_png_bytes(&png, "vehicules").unwrap();
    let mut colors: Vec<[u8; 3]> = image
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| [p[0] & 0xF0, p[1] & 0xF0, p[2] & 0xF0])
        .collect();
    colors.sort_unstable();
    colors.dedup();
    assert!(colors.len() > 30, "{} couleurs", colors.len());
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(PathBuf::from(dir).join("vehicules.png"), &png).unwrap();
    }
}
