//! Casse des voitures par MCP et par Luau : frapper, lire, régler, réparer, annuler.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_script::{ScriptHost, register_script_component, run_scripts};
use se_vehicle::damage::{Role, parts::usual_place, step::body_box};
use se_vehicle::{RealCarParams, VehicleParams};
use serde_json::{Value, json};

struct Rig {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Rig {
    fn new(name: &str) -> Self {
        let assets = std::env::temp_dir().join(format!("se_mcp_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(assets.join("scripts")).unwrap();
        std::fs::write(assets.join(format!("{name}.glb")), named_car()).unwrap();
        se_core::register_asset_root(assets.clone());
        let mut engine = Engine::new(20.0).unwrap();
        register_script_component(&mut engine.registry).unwrap();
        se_vehicle::install(&mut engine).unwrap();
        se_script_api::install(&mut engine).unwrap();
        let host = ScriptHost::new(assets.join("scripts"), engine.registry.clone()).unwrap();
        engine.world.insert_non_send(host);
        engine.add_fixed_systems(run_scripts);
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            assets,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<String, String> {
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
        rx.try_recv().unwrap().map(|content| {
            content
                .into_iter()
                .filter_map(|c| match c {
                    ToolContent::Text(t) => Some(t),
                    ToolContent::Json(v) => Some(v.to_string()),
                    ToolContent::Png(_) => None,
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        let text = self
            .call(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"));
        serde_json::from_str(&text).unwrap_or(Value::String(text))
    }

    /// Berline réaliste dont le modèle nomme toutes ses pièces.
    fn car(&mut self, name: &str, x: f64) -> u64 {
        let car = self.ok(
            "vehicle_spawn",
            json!({ "preset": "berline", "position": [x, 0, 0] }),
        );
        let id = car["id"].as_u64().unwrap();
        self.ok(
            "set_component",
            json!({ "id": id, "name": "Model3d", "value": { "model": format!("{name}.glb") } }),
        );
        id
    }

    fn damage(&mut self, id: u64) -> Value {
        self.ok("vehicle_damage", json!({ "id": id }))
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.assets);
    }
}

/// En-tête de `.glb` qui nomme toutes les pièces : la casse n'en lit pas plus.
fn named_car() -> Vec<u8> {
    let params = VehicleParams::RealCar(RealCarParams::preset("berline").unwrap());
    let (low, high) = body_box(&params);
    let (mut nodes, mut meshes, mut accessors) = (Vec::new(), Vec::new(), Vec::new());
    for role in Role::ALL {
        let place = usual_place(role, low, high);
        let half = (place.high - place.low) * 0.5;
        nodes.push(json!({
            "name": role.name(), "mesh": meshes.len(),
            "translation": place.center().to_array()
        }));
        meshes.push(json!({ "primitives": [{ "attributes": { "POSITION": accessors.len() } }] }));
        accessors.push(json!({ "min": (-half).to_array(), "max": half.to_array() }));
    }
    let list: Vec<usize> = (0..nodes.len()).collect();
    let doc = json!({
        "scene": 0, "scenes": [{ "nodes": list }],
        "nodes": nodes, "meshes": meshes, "accessors": accessors
    });
    let text = doc.to_string().into_bytes();
    let mut glb = b"glTF".to_vec();
    for n in [2, 20 + text.len() as u32, text.len() as u32, 0x4E4F_534A] {
        glb.extend(n.to_le_bytes());
    }
    glb.extend(text);
    glb
}

fn has(list: &Value, name: &str) -> bool {
    list.as_array().unwrap().iter().any(|v| v == name)
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("nombre attendu : {v}"))
}

/// « Lance cette voiture contre un mur à 50 km/h » : un appel rend le tableau, la boîte noire
/// garde les courbes, réparer la vide et annuler rend tout.
#[test]
fn a_wall_trial_returns_the_table_and_fills_the_black_box() {
    let mut rig = Rig::new("casse_essai");
    let id = rig.car("casse_essai", 0.0);
    for trial in ["wall_50", "wall_56", "pole_front_40", "pole_side_32"] {
        let hit = rig.ok("vehicle_crash", json!({ "id": id, "trial": trial }));
        assert_eq!(hit["trial"]["ok"], true, "{hit}");
        assert!(hit["trial"]["rows"].as_array().unwrap().len() >= 2, "{hit}");
        assert!(hit["black_box"]["decel_g"].is_null(), "{hit}");
        let read = rig.ok("vehicle_black_box", json!({ "id": id, "curves": true }));
        let shock = &read["shocks"][0];
        assert_eq!(shock["peak_g"], hit["black_box"]["peak_g"], "{read}");
        assert!(shock["decel_g"].as_array().unwrap().len() > 30, "{read}");
        // Un essai se fait sur une voiture neuve.
        let error = rig
            .call("vehicle_crash", json!({ "id": id, "trial": trial }))
            .unwrap_err();
        assert!(error.contains("réparer"), "{error}");
        rig.ok("vehicle_repair", json!({ "id": id }));
        let read = rig.ok("vehicle_black_box", json!({ "id": id }));
        assert_eq!(read["shocks"], json!([]), "{read}");
    }
    let error = rig
        .call("vehicle_crash", json!({ "id": id, "trial": "mur" }))
        .unwrap_err();
    assert!(error.contains("pole_side_32"), "{error}");
    let error = rig
        .call(
            "vehicle_crash",
            json!({ "id": id, "trial": "wall_50", "speed_kmh": 70 }),
        )
        .unwrap_err();
    assert!(error.contains("seul"), "{error}");
}

#[test]
fn a_test_crash_breaks_the_front_and_undo_gives_the_car_back() {
    let mut rig = Rig::new("casse_choc");
    let id = rig.car("casse_choc", 0.0);
    let new = rig.damage(id);
    assert_eq!(new["intact"], true, "{new}");
    assert_eq!(new["known_parts"].as_array().unwrap().len(), 32);
    let hit = rig.ok("vehicle_crash", json!({ "id": id, "speed_kmh": 60 }));
    assert_eq!(hit["face"], "front", "{hit}");
    assert!((45.0..95.0).contains(&num(&hit["depth_cm"])), "{hit}");
    assert!(
        has(&hit["fallen"], "bumper_front") && has(&hit["broken"], "headlight_l"),
        "{hit}"
    );
    assert!(num(&hit["driving_percent"]["front"]) > 60.0, "{hit}");
    assert_ne!(hit["engine"], "none");
    let seen = rig.damage(id);
    assert_eq!(seen["dents"][0]["face"], "front");
    assert_eq!(seen["dents"][0]["depth_cm"], hit["depth_cm"]);
    assert_eq!(seen["fallen"], hit["fallen"]);
    assert_eq!(seen["driving_percent"], hit["driving_percent"]);
    let ground = seen["on_ground"].as_array().unwrap().len();
    assert_eq!(ground, hit["fallen"].as_array().unwrap().len(), "{seen}");
    // La casse et les pièces survivent aux pas suivants.
    rig.ok("step", json!({ "n": 10 }));
    assert_eq!(rig.damage(id)["dents"], seen["dents"]);
    rig.ok("undo", json!({}));
    rig.ok("step", json!({ "n": 2 }));
    let back = rig.damage(id);
    assert_eq!(back["intact"], true, "{back}");
    assert!(back["on_ground"].as_array().unwrap().is_empty(), "{back}");
    assert_eq!(num(&back["driving_percent"]["front"]), 0.0);
    rig.ok("redo", json!({}));
    assert_eq!(rig.damage(id)["fallen"], seen["fallen"]);
}

#[test]
fn undo_brings_back_a_light_dent_too() {
    let mut rig = Rig::new("casse_leger");
    let id = rig.car("casse_leger", 0.0);
    // Un choc trop faible pour abîmer la conduite, puis un fort.
    rig.ok(
        "vehicle_crash",
        json!({ "id": id, "speed_kmh": 6, "width": 0.3 }),
    );
    let light = rig.damage(id)["dents"].clone();
    assert_eq!(light.as_array().unwrap().len(), 1);
    rig.ok(
        "vehicle_crash",
        json!({ "id": id, "side": "rear", "speed_kmh": 80 }),
    );
    rig.ok("step", json!({ "n": 3 }));
    rig.ok("undo", json!({}));
    rig.ok("step", json!({ "n": 3 }));
    assert_eq!(rig.damage(id)["dents"], light);
}

#[test]
fn every_side_can_be_hit() {
    let mut rig = Rig::new("casse_cotes");
    for (i, (side, face)) in [
        ("rear", "rear"),
        ("gauche", "left"),
        ("right", "right"),
        ("toit", "roof"),
        ("front_left", "front"),
        ("arrière droite", "rear"),
    ]
    .into_iter()
    .enumerate()
    {
        let id = rig.car("casse_cotes", i as f64 * 8.0);
        let hit = rig.ok(
            "vehicle_crash",
            json!({ "id": id, "side": side, "speed_kmh": 60 }),
        );
        assert_eq!(hit["face"], face, "{side} : {hit}");
        assert!(num(&hit["depth_cm"]) > 15.0, "{side} : {hit}");
    }
    // Un point et une direction ; un poteau enfonce plus qu'un mur, à énergie égale.
    let deep = |rig: &mut Rig, x: f64, width: f64| {
        let id = rig.car("casse_cotes", x);
        let hit = rig.ok(
            "vehicle_crash",
            json!({ "id": id, "point": [-0.9, 0.1, -0.3], "direction": [1, 0, 0],
                    "energy_kj": 40, "width": width }),
        );
        assert!((num(&hit["energy_kj"]) - 40.0).abs() < 0.1, "{hit}");
        assert_eq!(hit["face"], "left");
        num(&hit["depth_cm"])
    };
    let (pole, wall) = (deep(&mut rig, 60.0, 0.3), deep(&mut rig, 70.0, 4.0));
    assert!(pole > 1.5 * wall, "{pole} {wall}");
}

#[test]
fn settings_change_the_crash_and_errors_say_what_exists() {
    let mut rig = Rig::new("casse_reglages");
    let soft = rig.car("casse_reglages", 0.0);
    let hard = rig.car("casse_reglages", 10.0);
    rig.ok(
        "vehicle_damage_settings",
        json!({ "id": hard, "stiffness": 3, "hold": 4, "glass": false, "fire": false }),
    );
    let a = rig.ok("vehicle_crash", json!({ "id": soft, "speed_kmh": 60 }));
    let b = rig.ok("vehicle_crash", json!({ "id": hard, "speed_kmh": 60 }));
    assert!(num(&b["depth_cm"]) < 0.7 * num(&a["depth_cm"]), "{a} {b}");
    assert!(b["broken"].as_array().unwrap().is_empty(), "{b}");
    assert_eq!(b["engine"], "none");
    // Tous à la fois : les réglages non donnés restent.
    let all = rig.ok(
        "vehicle_damage_settings",
        json!({ "material": "aluminium_alloy", "debris_seconds": 5 }),
    );
    assert_eq!(all["changed"], 2, "{all}");
    let shell = rig.damage(hard)["shell"].clone();
    assert_eq!(shell["material"], "aluminium_alloy");
    assert_eq!(num(&shell["stiffness"]), 3.0);
    rig.ok("undo", json!({}));
    assert_eq!(rig.damage(hard)["shell"]["material"], "steel");

    for (tool, args, says) in [
        (
            "vehicle_damage_settings",
            json!({ "id": soft, "material": "alumnium" }),
            "aluminium",
        ),
        (
            "vehicle_damage_settings",
            json!({ "id": soft, "material": "aluminium" }),
            "aluminium_alloy",
        ),
        (
            "vehicle_damage_settings",
            json!({ "id": soft, "hold": 0 }),
            "0.05",
        ),
        (
            "vehicle_damage_settings",
            json!({ "id": soft }),
            "stiffness",
        ),
        (
            "vehicle_crash",
            json!({ "id": soft, "side": "dessous" }),
            "front_left",
        ),
        (
            "vehicle_crash",
            json!({ "id": soft, "speed_kmh": 5000 }),
            "400",
        ),
        (
            "vehicle_crash",
            json!({ "id": soft, "point": [0, 0, 30] }),
            "caisse",
        ),
        ("vehicle_crash", json!({ "id": 999 }), "999"),
        ("vehicle_damage", json!({ "id": 999 }), "999"),
        (
            "vehicle_repair",
            json!({ "id": soft, "part": "voile" }),
            "door_fl",
        ),
    ] {
        let error = rig.call(tool, args.clone()).unwrap_err();
        assert!(error.contains(says), "{tool} {args} : {error}");
    }
    rig.ok(
        "vehicle_damage_settings",
        json!({ "id": soft, "enabled": false }),
    );
    let error = rig
        .call("vehicle_crash", json!({ "id": soft }))
        .unwrap_err();
    assert!(error.contains("enabled"), "{error}");
}

#[test]
fn repair_one_part_or_everything() {
    let mut rig = Rig::new("casse_repare");
    let id = rig.car("casse_repare", 0.0);
    rig.ok("vehicle_crash", json!({ "id": id, "speed_kmh": 60 }));
    rig.ok(
        "vehicle_crash",
        json!({ "id": id, "side": "left", "speed_kmh": 70 }),
    );
    rig.ok("step", json!({ "n": 5 }));
    let wreck = rig.damage(id);
    assert!(has(&wreck["fallen"], "door_fl"), "{wreck}");
    let done = rig.ok(
        "vehicle_repair",
        json!({ "id": id, "part": "portière avant gauche" }),
    );
    assert_eq!(done["repaired"], json!(["door_fl"]));
    let after = rig.damage(id);
    assert!(!has(&after["fallen"], "door_fl"), "{after}");
    assert!(has(&after["fallen"], "bumper_front"), "{after}");
    assert_eq!(after["dents"], wreck["dents"]);
    let ground = |v: &Value, part: &str| {
        let list = v["on_ground"].as_array().unwrap();
        list.iter().any(|p| p["part"] == part)
    };
    assert!(!ground(&after, "door_fl") && ground(&after, "bumper_front"));

    // Tout, par les deux outils ; l'annulation rend l'épave et ses pièces.
    for (tool, args) in [
        ("vehicle_repair", json!({ "id": id })),
        ("vehicle_set_params", json!({ "id": id, "repair": true })),
    ] {
        rig.ok(tool, args);
        rig.ok("step", json!({ "n": 2 }));
        let new = rig.damage(id);
        assert_eq!(new["intact"], true, "{tool} : {new}");
        assert!(new["on_ground"].as_array().unwrap().is_empty(), "{new}");
        assert_eq!(num(&new["driving_percent"]["left"]), 0.0, "{new}");
        rig.ok("undo", json!({}));
        rig.ok("step", json!({ "n": 2 }));
        let old = rig.damage(id);
        assert_eq!(old["fallen"], after["fallen"], "{tool}");
        assert!(ground(&old, "bumper_front"), "{tool} : {old}");
    }
}

#[test]
fn a_lost_wheel_comes_back_with_its_name() {
    let mut rig = Rig::new("casse_roue");
    let id = rig.car("casse_roue", 0.0);
    rig.ok("vehicle_damage_settings", json!({ "id": id, "hold": 0.1 }));
    let hit = rig.ok(
        "vehicle_crash",
        json!({ "id": id, "side": "front_left", "speed_kmh": 90 }),
    );
    assert!(has(&hit["fallen"], "wheel_fl"), "{hit}");
    let burst = |rig: &mut Rig| {
        let car = rig.ok("vehicle_status", json!({ "id": id }))["car"].clone();
        car["burst_tyres"].as_array().unwrap().contains(&json!(0))
    };
    assert!(burst(&mut rig));
    rig.ok("vehicle_repair", json!({ "id": id, "part": "roue_avg" }));
    assert!(!burst(&mut rig));
    assert!(!has(&rig.damage(id)["fallen"], "wheel_fl"));
}

#[test]
fn a_script_crashes_reads_sets_repairs_and_hears_about_it() {
    let mut rig = Rig::new("casse_luau");
    let id = rig.car("casse_luau", 0.0);
    let source = r#"
function on_start(self: EntityId)
    message.on("vehicle_damage", "choc")
    local auto = AUTO
    vehicle.shell(auto, { stiffness = 0.8 })
    local coup = vehicle.crash(auto, { side = "front", speed_kmh = 60 })
    local etat = vehicle.damage(auto)
    local boite = vehicle.black_box(auto)
    local repare = vehicle.repair(auto, "hood")
    local reste = vehicle.damage(auto)
    vehicle.repair(auto)
    local ok, erreur = pcall(vehicle.crash, auto, { side = "dessous" })
    entity.set(self, "Data", {
        tombees = coup.fallen, creux = etat.dents[1].depth_cm, raideur = etat.shell.stiffness,
        repare = repare, encore = #reste.dents, neuve = vehicle.damage(auto).intact,
        erreur = tostring(erreur), pic = boite[1].peak_g, points = #boite[1].decel_g,
    })
end
function choc(self: EntityId, info: any, auto: EntityId?)
    local data = entity.get(self, "Data")
    data.recu = { auto = auto, tombees = info.fallen, kmh = info.jolt_kmh }
    entity.set(self, "Data", data)
end
"#
    .replace("AUTO", &id.to_string());
    rig.ok(
        "write_script",
        json!({ "path": "casse.luau", "source": source }),
    );
    rig.ok(
        "create_entity",
        json!({ "components": { "Name": "arbitre", "Script": { "path": "casse.luau" } } }),
    );
    rig.ok("step", json!({ "n": 3 }));
    let mut found = Value::Null;
    for entity in 1..60 {
        if let Ok(text) = rig.call("get_component", json!({ "id": entity, "name": "Data" })) {
            found = serde_json::from_str(&text).unwrap();
            break;
        }
    }
    let logs = rig.call("get_logs", json!({}));
    assert!(has(&found["tombees"], "bumper_front"), "{found} {logs:?}");
    assert!(num(&found["creux"]) > 45.0, "{found}");
    assert!((20.0..60.0).contains(&num(&found["pic"])), "{found}");
    assert!(num(&found["points"]) > 30.0, "{found}");
    assert!((num(&found["raideur"]) - 0.8).abs() < 1e-3, "{found}");
    assert_eq!(found["repare"], json!(["hood"]));
    assert_eq!(num(&found["encore"]), 1.0);
    assert_eq!(found["neuve"], true);
    assert!(
        found["erreur"].as_str().unwrap().contains("front_left"),
        "{found}"
    );
    assert_eq!(num(&found["recu"]["auto"]) as u64, id, "{found}");
    assert_eq!(found["recu"]["tombees"], found["tombees"]);
    assert!(num(&found["recu"]["kmh"]) > 60.0, "{found}");
}

#[test]
fn the_shell_can_be_added_by_hand_but_not_the_damage() {
    let mut rig = Rig::new("casse_composants");
    let shell = rig.ok("describe_component", json!({ "name": "VehicleShell" }));
    assert_eq!(shell["example"]["material"], "steel", "{shell}");
    assert!(has(&shell["fields"], "debris_seconds"), "{shell}");
    for name in ["VehicleDamage", "VehicleDebris"] {
        let engine = rig.ok("describe_component", json!({ "name": name }));
        assert!(engine["note"].is_string(), "{engine}");
    }
}
