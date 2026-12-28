//! Phase 227 : fabriquer un avertisseur d'une phrase par MCP, le régler, le poser, l'écouter.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_audio::Horn;
use se_command::{CommandHistory, EntityId, entity_by_id};
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_vehicle::{Vehicle, VehicleEquipment, VehicleKind};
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
        let assets = std::env::temp_dir().join(format!(
            "se_horn_tools_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&assets).unwrap();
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

    fn add(&mut self, components: Value) -> EntityId {
        let id = self.ok("create_entity", json!({ "components": components }))["id"]
            .as_u64()
            .unwrap();
        EntityId(id)
    }

    fn horn(&mut self, id: EntityId) -> Option<Horn> {
        let world = &mut self.engine.world;
        let entity = entity_by_id(world, id).unwrap();
        world.get::<Horn>(entity).cloned()
    }
}

#[test]
fn a_sentence_makes_a_horn_for_a_car_and_undo_brings_the_old_one_back() {
    let mut s = Session::new();
    let car = s.ok(
        "vehicle_spawn",
        json!({ "kind": "car", "position": [0, 0, 0] }),
    );
    let id = EntityId(car["id"].as_u64().unwrap());

    // Sans rien demander : celui d'usine, mesuré.
    let factory = s.ok("horn_sound", json!({ "id": id.0 }));
    assert_eq!(
        (&factory["factory"], &factory["own"]),
        (&json!("voiture"), &json!(false))
    );
    assert!(s.horn(id).is_none(), "lire ne change rien");

    let truck = s.ok(
        "horn_sound",
        json!({ "id": id.0, "describe": "klaxon de camion très grave" }),
    );
    assert_eq!(truck["horn"]["kind"], "air");
    let level = truck["check"]["level_db"].as_f64().unwrap();
    assert!((100.0..140.0).contains(&level), "{truck}");
    for note in truck["check"]["notes"].as_array().unwrap() {
        let (asked, heard) = (note[0].as_f64().unwrap(), note[1].as_f64().unwrap());
        assert!((heard / asked - 1.0).abs() < 0.05, "{note}");
    }
    let low = s.horn(id).unwrap();

    // Une pièce à la fois, le reste ne bouge pas.
    let air = json!({ "air": { "pressure": 7.0 }, "volume": 0.5 });
    s.ok("horn_sound", json!({ "id": id.0, "settings": air }));
    let tuned = s.horn(id).unwrap();
    assert_eq!((tuned.air.pressure, tuned.volume), (7.0, 0.5));
    assert_eq!(
        (tuned.air.cavity, &tuned.notes),
        (low.air.cavity, &low.notes)
    );

    s.ok("undo", json!({}));
    assert_eq!(s.horn(id), Some(low));
    s.ok("horn_sound", json!({ "id": id.0, "auto": true }));
    assert_eq!(s.horn(id), None);

    // Klaxonner : par l'équipement, comme un script.
    s.ok("vehicle_equip", json!({ "id": id.0, "horn": true }));
    let entity = entity_by_id(&mut s.engine.world, id).unwrap();
    assert!(s.engine.world.get::<Vehicle>(entity).unwrap().kind() == VehicleKind::Car);
    assert!(s.engine.world.get::<VehicleEquipment>(entity).unwrap().horn);
}

#[test]
fn any_object_can_sound_and_the_try_is_a_file_to_listen_to() {
    let mut s = Session::new();
    let quay = s.add(json!({ "Transform3d": {} }));
    assert_eq!(
        s.ok("horn_sound", json!({ "id": quay.0 }))["horn"],
        Value::Null
    );
    s.ok(
        "horn_sound",
        json!({ "id": quay.0, "describe": "corne de brume", "sounding": true }),
    );
    assert!(s.horn(quay).unwrap().sounding);
    s.ok("horn_sound", json!({ "id": quay.0, "sounding": false }));
    let kept = s.horn(quay).unwrap();
    assert!(!kept.sounding && kept.notes[0].hz < 130.0);

    // Sans entité : un essai seul, écrit en fichier.
    let made = s.ok(
        "horn_sound",
        json!({ "preset": "train", "preview": "captures/train.wav" }),
    );
    assert_eq!(made["check"]["notes"].as_array().unwrap().len(), 5);
    let file = s.assets.join("captures/train.wav");
    assert!(std::fs::metadata(&file).unwrap().len() > 100_000);

    for (args, word) in [
        (json!({ "preset": "trompette" }), "paquebot"),
        (json!({ "describe": "" }), "phrase vide"),
        (json!({ "settings": { "tuyau": 1 } }), "tuyau"),
        (json!({ "sounding": true }), "id"),
        (json!({ "preset": "train", "auto": true }), "auto"),
        (json!({ "id": 999 }), "999"),
    ] {
        let error = s.call("horn_sound", args.clone()).unwrap_err();
        assert!(error.contains(word), "{args} : {error}");
    }
    std::fs::remove_dir_all(&s.assets).unwrap();
}
