//! Conducteurs et passagers : chaque sorte de véhicule, trois tailles de corps, montée,
//! descente et éjection, par les outils MCP. `SE_SHOT_DIR=dossier` enregistre les captures.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::{CommandHistory, EntityId};
use se_core::Engine;
use se_ecs::{Model3d, Sitting, Transform3d};
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::TextureFilter;
use se_vehicle::{Seated, VehicleState};
use serde_json::{Value, json};

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
    assets: PathBuf,
}

impl Session {
    fn new() -> Self {
        // Les modèles calculés par le MCP vont dans un dossier à part.
        let assets = std::env::temp_dir().join(format!(
            "se_occupants_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(assets.join("models")).unwrap();
        std::fs::copy(
            crate::assets().join("models/personnage.glb"),
            assets.join("models/personnage.glb"),
        )
        .unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        se_anim::install_anim(&mut engine, assets.clone(), true).unwrap();
        se_vehicle::install(&mut engine).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            capturer: Capturer::new(assets.clone(), TextureFilter::Linear),
            assets,
        }
    }

    fn end(self) {
        let _ = std::fs::remove_dir_all(&self.assets);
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
            assets_root: &self.assets,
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

    fn person(&mut self, at: [f32; 3], size: f32) -> u64 {
        let made = self.json(
            "create_entity",
            json!({"components": {"Name": "personne",
                "Model3d": {"model": "models/personnage.glb"},
                "CrowdLook": {"top": [1.0, 0.35, 0.0], "bottom": [0.35, 0.1, 0.5]},
                "Transform3d": {"translation": at, "scale": [size, size, size]}}}),
        );
        made["id"].as_u64().unwrap()
    }

    fn floor(&mut self) {
        self.json(
            "create_entity",
            json!({"components": {"Name": "sol",
                "Transform3d": {"translation": [0, -0.5, 0]},
                "Collider3d": {"shape": {"box": {"half_extents": [200, 0.5, 200]}}}}}),
        );
    }

    fn steps(&mut self, n: u32) {
        for _ in 0..n {
            self.engine.tick();
        }
    }

    /// Capture enregistrée si `SE_SHOT_DIR` est donné.
    fn shot(&mut self, name: &str, eye: [f32; 3], look_at: [f32; 3]) {
        let Some(dir) = std::env::var_os("SE_SHOT_DIR") else {
            return;
        };
        let out = self.call(
            "screenshot",
            json!({"width": 1280, "height": 720, "eye": eye, "look_at": look_at}),
        );
        let png = out.unwrap().into_iter().find_map(|c| match c {
            ToolContent::Png(p) => Some(p),
            _ => None,
        });
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(PathBuf::from(dir).join(name), png.unwrap()).unwrap();
    }

    fn get<T: bevy_ecs::component::Component + Clone>(&mut self, id: u64) -> Option<T> {
        let e = se_ecs::find_entity(&mut self.engine.world, EntityId(id))?;
        self.engine.world.get::<T>(e).cloned()
    }
}

const SIZES: [f32; 3] = [0.86, 1.0, 1.12];

/// Dans chaque véhicule fermé, une personne de 1,52 m à 1,98 m tient sous le toit, les mains au
/// volant et les pieds au plancher.
#[test]
fn everyone_fits_their_seat() {
    let mut s = Session::new();
    s.floor();
    let mut rides: Vec<(String, Value)> = Vec::new();
    for kind in ["car", "moto", "plane", "horse"] {
        rides.push((kind.into(), json!({ "kind": kind })));
    }
    for (preset, _) in se_vehicle::PRESETS {
        rides.push((preset.into(), json!({ "preset": preset })));
    }
    let mut wrong = Vec::new();
    let mut x = -100.0;
    for (name, mut args) in rides {
        for size in SIZES {
            x += 4.0;
            args["position"] = json!([x, 0.0, 0.0]);
            let car = s.json("vehicle_spawn", args.clone())["id"]
                .as_u64()
                .unwrap();
            let driver = s.person([x - 2.0, 0.0, 0.0], size);
            s.json("vehicle_enter", json!({"id": car, "passenger": driver}));
            s.steps(70);
            let cabin = s.json("vehicle_cabin", json!({ "id": car }));
            let body = &cabin["seats"][0]["body"];
            println!("{name} {size} : {body}");
            assert_eq!(body["progress"], 1.0, "{name} {body}");
            let near = |v: &Value, most: f64| v.as_f64().is_some_and(|v| v.abs() <= most);
            if body["head_clearance"].as_f64().is_some_and(|c| c < 0.015) {
                wrong.push(format!("{name} {size} : tête {}", body["head_clearance"]));
            }
            for hand in body["hands_to_wheel"].as_array().unwrap() {
                if !near(hand, 0.05) {
                    wrong.push(format!("{name} {size} : main à {hand} m"));
                }
            }
            for foot in body["feet_to_floor"].as_array().unwrap() {
                if !near(foot, 0.04) && !["moto", "horse"].contains(&name.as_str()) {
                    wrong.push(format!("{name} {size} : pied à {foot} m"));
                }
            }
            if !near(&body["hips_to_cushion"], 0.08) {
                wrong.push(format!(
                    "{name} {size} : hanches {}",
                    body["hips_to_cushion"]
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    s.end();
}

/// Images de la montée, de la conduite et de la descente.
#[test]
fn boarding_and_leaving_are_continuous() {
    let mut s = Session::new();
    s.floor();
    let car = s.json(
        "vehicle_spawn",
        json!({"kind": "car", "position": [0, 0, 0]}),
    )["id"]
        .as_u64()
        .unwrap();
    let bike = s.json(
        "vehicle_spawn",
        json!({"kind": "moto", "position": [6, 0, 0]}),
    )["id"]
        .as_u64()
        .unwrap();
    for (ride, x) in [(car, -2.6), (bike, 4.8)] {
        let person = s.person([x, 0.0, 1.5], 1.0);
        s.steps(2);
        let vehicle = se_ecs::find_entity(&mut s.engine.world, EntityId(ride)).unwrap();
        let body = se_ecs::find_entity(&mut s.engine.world, EntityId(person)).unwrap();
        let joints = |s: &Session| se_anim::entity_joint_positions(&s.engine.world, body).unwrap();
        let mut last = joints(&s);
        // Le bouton « monter » d'un joueur.
        se_vehicle::enter_vehicle(&mut s.engine.world, body, vehicle, None).unwrap();
        let mut fastest = (0.0_f32, String::new());
        let mut watch = |s: &Session, last: &mut Vec<(String, glam::Vec3)>, when: &str| {
            let now = joints(s);
            for ((name, a), (_, b)) in last.iter().zip(&now) {
                if ["corps", "personnage"].contains(&name.as_str()) {
                    continue;
                }
                let speed = a.distance(*b) * 20.0;
                if speed > fastest.0 {
                    fastest = (speed, format!("{name} {when}"));
                }
            }
            *last = now;
        };
        for i in 0..70 {
            s.steps(1);
            if i % 5 == 0 {
                s.shot(
                    &format!(
                        "{}_monte_{i:02}.png",
                        if ride == car { "voiture" } else { "moto" }
                    ),
                    [x - 3.0, 1.7, -2.6],
                    [x + 1.2, 0.8, 0.3],
                );
            }
            watch(&s, &mut last, &format!("monte {i}"));
        }
        assert_eq!(s.get::<Sitting>(person).unwrap().progress, 1.0);
        se_vehicle::exit_vehicle(&mut s.engine.world, body, false).unwrap();
        for i in 0..30 {
            s.steps(1);
            if i % 4 == 0 {
                s.shot(
                    &format!(
                        "{}_descend_{i:02}.png",
                        if ride == car { "voiture" } else { "moto" }
                    ),
                    [x - 3.0, 1.7, -2.6],
                    [x + 1.2, 0.8, 0.3],
                );
            }
            watch(&s, &mut last, &format!("descend {i}"));
        }
        assert!(s.get::<Sitting>(person).is_none());
        println!("{} m/s : {}", fastest.0, fastest.1);
        assert!(fastest.0 < 8.0, "à-coup : {fastest:?}");
    }
    s.end();
}

/// Un mur à 90 km/h : le conducteur traverse le pare-brise, tombe et se relève ; à 20 km/h il
/// reste assis.
#[test]
fn a_big_crash_throws_the_driver() {
    for (speed, thrown) in [(25.0, true), (5.5, false)] {
        let mut s = Session::new();
        s.floor();
        s.json(
            "create_entity",
            json!({"components": {"Name": "mur",
                "Transform3d": {"translation": [0, 1, -20]},
                "Collider3d": {"shape": {"box": {"half_extents": [6, 1, 0.5]}}}}}),
        );
        let car = s.json(
            "vehicle_spawn",
            json!({"kind": "car", "position": [0, 0, 0]}),
        )["id"]
            .as_u64()
            .unwrap();
        let driver = s.person([-2.0, 0.0, 0.0], 1.0);
        s.json("vehicle_enter", json!({"id": car, "passenger": driver}));
        s.steps(60);
        let entity = se_ecs::find_entity(&mut s.engine.world, EntityId(car)).unwrap();
        let mut state = s.get::<VehicleState>(car).unwrap();
        state.velocity = glam::Vec3::new(0.0, 0.0, -speed);
        state.speed = speed;
        s.engine.world.entity_mut(entity).insert(state);
        let mut out = None;
        for i in 0..160 {
            s.steps(1);
            if out.is_none() && s.get::<Seated>(driver).is_none() {
                out = Some(i);
            }
            if let Some(from) = out
                && (i - from) % 3 == 0
                && i - from < 40
            {
                s.shot(
                    &format!("choc_{:02}.png", i - from),
                    [-7.0, 3.0, -14.0],
                    [0.0, 1.0, -17.5],
                );
            }
        }
        assert_eq!(out.is_some(), thrown, "à {speed} m/s");
        if thrown {
            let rag = s.get::<se_anim::ActiveRagdoll>(driver).unwrap();
            println!("chutes {}, état {:?}", rag.falls, rag.state);
            assert_eq!(rag.falls, 1);
            let at = s.get::<Transform3d>(driver).unwrap().translation;
            assert!(at.y.abs() < 1.6, "{at}");
            assert!(s.get::<Model3d>(driver).is_some());
        }
        s.end();
    }
}
