//! Équiper le break de `demos/piste-essais` par MCP et par Luau : ouvrir, passer les rapports,
//! couper le moteur, appuyer sur ce qu'on regarde.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_vehicle::mechanism::{Part, Rig};
use serde_json::{Value, json};

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Session {
    fn new() -> Self {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/piste-essais/assets");
        se_core::register_asset_root(assets.clone());
        let mut engine = Engine::new(20.0).unwrap();
        se_vehicle::install(&mut engine).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            assets,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let (request, mut rx) = McpRequest::new("test", tool, args);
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
        let content = rx.try_recv().unwrap()?;
        Ok(content
            .into_iter()
            .find_map(|c| match c {
                ToolContent::Json(v) => Some(v),
                ToolContent::Text(t) => serde_json::from_str(&t).ok(),
                ToolContent::Png(_) => None,
            })
            .unwrap_or_default())
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"))
    }

    fn car(&mut self) -> u64 {
        let car = self.ok(
            "vehicle_spawn",
            json!({ "type": "vehicles/cevenne.sevehicle", "position": [0, 0, 0] }),
        );
        car["id"].as_u64().unwrap()
    }

    fn status(&mut self, id: u64) -> Value {
        self.ok("vehicle_status", json!({ "id": id }))
    }
}

#[test]
fn the_model_names_a_whole_powertrain() {
    let s = Session::new();
    let rig = Rig::of_model("models/voitures/cevenne.glb");
    assert_eq!(rig.cylinders(), 4);
    assert!(rig.has_engine());
    for part in [
        Part::Rack,
        Part::Turbo,
        Part::ShaftIn,
        Part::ShaftOut,
        Part::Gear(5),
        Part::Dog(4),
        Part::Differential,
        Part::GearLever,
        Part::Handbrake,
        Part::Screen,
        Part::Driveshaft(1),
        Part::Spring(3),
        Part::Window(2),
    ] {
        assert!(rig.find(part).is_some(), "{part:?} absent du modèle");
    }
    // L'axe de pivot des roues avant penche vers l'arrière et vers l'intérieur.
    for wheel in 0..2 {
        let (foot, axis) = rig.kingpin(wheel).unwrap();
        assert!(
            axis.y > 0.95 && axis.x * foot.x < 0.0 && axis.z > 0.0,
            "{axis}"
        );
    }
    let controls = rig.controls();
    for name in ["window_fl", "door_fl", "trunk", "hazard", "start", "volume"] {
        assert!(controls.contains(&name), "{name} absent de {controls:?}");
    }
    drop(s);
}

#[test]
fn an_ai_opens_the_car_and_undoes_it() {
    let mut s = Session::new();
    let id = s.car();
    let before = s.ok("vehicle_equip", json!({ "id": id }));
    assert_eq!(before["gears"], 6);
    assert_eq!(before["mechanics"], true);
    let open = s.ok(
        "vehicle_equip",
        json!({ "id": id, "windows": { "fl": 1 }, "trunk": 1, "press": "window_rr" }),
    );
    assert_eq!(open["windows"], json!([1.0, 0.0, 0.0, 1.0]));
    s.ok("undo", json!({}));
    let back = s.ok("vehicle_equip", json!({ "id": id }));
    assert_eq!(back["windows"], json!([0.0, 0.0, 0.0, 0.0]));
    let wrong = s.call("vehicle_equip", json!({ "id": id, "press": "turbo" }));
    assert!(wrong.unwrap_err().contains("window_fl"));
    let wrong = s.call("vehicle_equip", json!({ "id": id, "gear": 7 }));
    assert!(wrong.unwrap_err().contains("6 rapports"));
}

#[test]
fn a_manual_gearbox_waits_for_the_driver() {
    let mut s = Session::new();
    let id = s.car();
    s.ok("step", json!({ "n": 20 }));
    s.ok(
        "vehicle_equip",
        json!({ "id": id, "gearbox": "manual", "gear": 0 }),
    );
    s.ok("vehicle_drive", json!({ "id": id, "throttle": 1 }));
    s.ok("step", json!({ "n": 40 }));
    let car = s.status(id);
    assert!(
        car["speed_kmh"].as_f64().unwrap() < 1.0,
        "point mort : {car}"
    );
    s.ok("vehicle_equip", json!({ "id": id, "gear": 1 }));
    s.ok("step", json!({ "n": 160 }));
    let first = s.status(id)["speed_kmh"].as_f64().unwrap();
    // La première monte au rupteur et y reste.
    assert!((20.0..48.0).contains(&first), "{first} km/h en première");
    s.ok("vehicle_equip", json!({ "id": id, "gear": 2 }));
    s.ok("step", json!({ "n": 160 }));
    let second = s.status(id)["speed_kmh"].as_f64().unwrap();
    assert!(second > first + 15.0, "{second} km/h en seconde");
    s.ok("vehicle_equip", json!({ "id": id, "engine": false }));
    s.ok("step", json!({ "n": 100 }));
    let coasting = s.status(id)["speed_kmh"].as_f64().unwrap();
    assert!(coasting < second, "moteur coupé : {coasting} km/h");
}
