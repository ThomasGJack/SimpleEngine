//! Critère de la phase 168 rejoué par MCP : une IA crée bateaux et sous-marin, mesure leur
//! flottaison, les fait naviguer, les perce, les pompe et regarde leur sillage.
//!
//! `SE_SHOT_DIR=dossier` enregistre les captures.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::{ImageData, OffscreenRenderer, TextureFilter};
use serde_json::{Value, json};

struct Rig {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    root: PathBuf,
    assets: PathBuf,
    capturer: Capturer,
    png: Option<Vec<u8>>,
}

impl Rig {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("se_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let assets = root.join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        se_liquid::install_liquids(&mut engine);
        se_vehicle::install(&mut engine).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(assets.clone(), TextureFilter::Linear),
            root,
            assets,
            png: None,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let size = client::game_ui::ui_size((1280, 720));
        let assets = self.assets.clone();
        // Ce que fait la boucle du client avant chaque appel.
        for line in client::race_view::headless_ui(
            &mut self.engine.world,
            &self.engine.registry,
            &assets,
            size,
        ) {
            assert!(line.starts_with("UI en jeu"), "{line}");
        }
        let (request, mut rx) = McpRequest::new("test", tool, args);
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, r: &se_mcp::ScreenshotRequest| capturer.capture(engine, r);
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
        let content = rx.try_recv().unwrap()?;
        let mut out = Value::Null;
        for c in content {
            match c {
                ToolContent::Text(t) => {
                    out = serde_json::from_str(&t).unwrap_or(Value::String(t));
                }
                ToolContent::Json(v) => out = v,
                ToolContent::Png(p) => self.png = Some(p),
            }
        }
        client::race_view::headless_ui(
            &mut self.engine.world,
            &self.engine.registry,
            &assets,
            size,
        );
        Ok(out)
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"))
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("nombre attendu : {v}"))
}

fn sea(rig: &mut Rig) {
    rig.ok(
        "create_entity",
        json!({ "components": { "Environment": { "time_of_day": 10.0, "season": "summer" } } }),
    );
    rig.ok(
        "create_entity",
        json!({ "components": { "Name": "Soleil", "Transform3d": { "translation": [0, 10, 0], "rotation": [-40, 35, 0] },
                "DirectionalLight": { "intensity": 3.0 } } }),
    );
    rig.ok(
        "create_entity",
        json!({ "components": { "Name": "Mer", "Transform3d": { "translation": [0, 0, 0] },
                "Water": { "size": [2000, 2000], "wave_height": 0.0, "depth": 400 } } }),
    );
}

fn shot(rig: &mut Rig, name: &str, eye: [f64; 3], at: [f64; 3]) -> Vec<u8> {
    rig.ok(
        "screenshot",
        json!({ "width": 1280, "height": 720, "eye": eye, "look_at": at }),
    );
    let png = rig.png.take().unwrap();
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), &png).unwrap();
    }
    png
}

/// Pixels de deux captures qui diffèrent nettement, en points de l'eau (X, Z) sous une caméra
/// qui regarde droit vers le bas depuis `eye`.
fn changed(before: &[u8], after: &[u8], eye: [f64; 3]) -> Vec<[f64; 2]> {
    let read = |png: &[u8]| ImageData::from_png_bytes(png, "capture").unwrap();
    let (a, b) = (read(before), read(after));
    let (w, h) = (a.width() as usize, a.height() as usize);
    // Champ vertical de la capture : 60°.
    let scale = eye[1] * 30f64.to_radians().tan() / (h as f64 / 2.0);
    let mut out = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            let gap = (0..3)
                .map(|c| a.rgba()[i + c].abs_diff(b.rgba()[i + c]))
                .max();
            if gap > Some(12) {
                out.push([
                    eye[0] + (x as f64 - w as f64 / 2.0) * scale,
                    eye[2] + (y as f64 - h as f64 / 2.0) * scale,
                ]);
            }
        }
    }
    out
}

#[test]
fn the_wake_opens_behind_the_boat() {
    let mut rig = Rig::new("naval_sillage");
    if OffscreenRenderer::new(16, 16).is_err() {
        assert!(std::env::var("SE_REQUIRE_GPU").is_err(), "pas de GPU");
        return;
    }
    sea(&mut rig);
    let made = rig.ok(
        "vehicle_design",
        json!({ "name": "remorqueur", "text": "un bateau de 24 m et 300 ch", "position": [0, 0, 60] }),
    );
    let id = made["id"].clone();
    rig.ok("vehicle_drive", json!({ "id": id, "throttle": 1 }));
    rig.ok("step", json!({ "n": 800 }));
    let s = rig.ok("vehicle_status", json!({ "id": id }));
    let at = [num(&s["position"][0]), num(&s["position"][2])];
    let look = |d: [f64; 3]| [at[0] + d[0], d[1], at[1] + d[2]];
    shot(
        &mut rig,
        "sillage_large",
        look([25.0, 16.0, 75.0]),
        look([0.0, 0.0, 15.0]),
    );
    shot(
        &mut rig,
        "sillage_poupe",
        look([-30.0, 9.0, -20.0]),
        look([0.0, 0.0, 25.0]),
    );
    let eye = look([0.0, 100.0, 45.0]);
    // Presque à la verticale : le haut de l'image reste vers l'avant.
    let down = look([0.0, 0.0, 44.9]);
    let with = shot(&mut rig, "sillage_dessus", eye, down);
    rig.ok("delete_entity", json!({ "id": id, "confirm": true }));
    let without = shot(&mut rig, "mer_seule", eye, down);
    // Loin derrière la coque, là où les vagues se sont séparées, tout le sillage tient dans l'angle de Kelvin, compté depuis l'étrave, plus la largeur
    // de la coque et un quart de vague : le bord d'une vague n'est pas une ligne.
    let bow = at[1] - 12.4;
    let points = changed(&without, &with, eye);
    let wave: Vec<_> = points.iter().filter(|p| p[1] > at[1] + 30.0).collect();
    let speed = num(&s["speed_ms"]);
    let margin = 4.4 + 0.25 * std::f64::consts::TAU * speed * speed / 9.81;
    let limit = 19.5f64.to_radians().tan();
    let outside = wave
        .iter()
        .filter(|p| (p[0] - at[0]).abs() > margin + limit * (p[1] - bow))
        .count();
    let widest = wave
        .iter()
        .map(|p| ((p[0] - at[0]).abs() / (p[1] - bow)).atan().to_degrees())
        .fold(0.0, f64::max);
    println!(
        "{} pixels de sillage, {outside} dehors, jusqu'à {widest:.1}°",
        wave.len()
    );
    assert!(wave.len() > 3000, "{}", wave.len());
    assert!((outside as f64) < 0.02 * wave.len() as f64, "{outside}");
    assert!(widest > 15.0, "{widest}");
}

#[test]
fn hulls_float_capsize_and_sink() {
    let mut rig = Rig::new("naval_coques");
    sea(&mut rig);
    // Archimède : 24 t sur 8 m × 3 m, un mètre de tirant d'eau.
    let made = rig.ok(
        "vehicle_design",
        json!({ "name": "barge", "family": "boat", "position": [0, 0, 0], "parts": {
            "coque": { "kind": "hull", "size": [3, 2, 8], "mass": 4800, "sections": [[-1, 1, -1, 1, 60], [1, 1, -1, 1, 60]] },
            "charge": { "kind": "load", "position": [0, -0.8, 0], "size": [0.5, 0.2, 1], "mass": 19200 }
        } }),
    );
    let draft = num(&made["masses"]["stability"]["draft_m"]);
    assert!((draft - 1.0).abs() < 0.02, "{made}");
    rig.ok("step", json!({ "n": 200 }));
    let s = rig.ok("vehicle_status", json!({ "id": made["id"] }));
    let measured = 1.0 - num(&s["position"][1]);
    assert!((measured - 1.0).abs() < 0.02, "{measured} m : {s}");

    // La même charge, au fond du canot puis en haut d'un mât.
    let mut boats = Vec::new();
    for (name, x, height) in [("bas", 20, 0.0), ("haut", 40, 3.0)] {
        let made = rig.ok(
            "vehicle_design",
            json!({ "name": name, "example": "bateau", "position": [x, 0, 0], "parts": {
                "coque": { "compartments": 4 },
                "cargaison": { "kind": "load", "position": [0, height, 0], "size": [0.6, 0.6, 0.6], "mass": 450 }
            } }),
        );
        let warned = made["advice"].to_string().contains("chavire");
        assert_eq!(warned, height > 1.0, "{}", made["advice"]);
        // Un coup de barre suffit à montrer s'il revient.
        rig.ok(
            "vehicle_drive",
            json!({ "id": made["id"], "throttle": 1, "steer": 1 }),
        );
        boats.push(made["id"].clone());
    }
    rig.ok("step", json!({ "n": 60 }));
    for id in &boats {
        rig.ok("vehicle_drive", json!({ "id": id }));
    }
    rig.ok("step", json!({ "n": 800 }));
    let heel = |rig: &mut Rig, id: &Value| {
        num(&rig.ok("vehicle_status", json!({ "id": id }))["roll_deg"]).abs()
    };
    let (low, high) = (heel(&mut rig, &boats[0]), heel(&mut rig, &boats[1]));
    println!("gîte : {low}° chargé en bas, {high}° chargé en haut");
    assert!(low < 5.0 && high > 90.0, "{low}° et {high}°");

    // Voie d'eau : il se remplit et coule ; bouché et vidé, il flotte de nouveau.
    let id = &boats[0];
    let hit = rig.ok("vehicle_leak", json!({ "id": id, "hole_cm2": 200 }));
    assert!(
        num(&hit["naval"]["compartments"][0]["hole_cm2"]) > 199.0,
        "{hit}"
    );
    rig.ok("step", json!({ "n": 1200 }));
    let s = rig.ok("vehicle_status", json!({ "id": id }));
    assert!(num(&s["naval"]["flooded_kg"]) > 1000.0, "{s}");
    assert!(num(&s["naval"]["depth_m"]) > 5.0, "{s}");
    let wrong = rig.call("vehicle_leak", json!({ "id": id, "compartment": 5 }));
    assert!(wrong.unwrap_err().contains("numérotés de 0"));
}

#[test]
fn a_boat_keeps_the_model_of_its_author() {
    let mut rig = Rig::new("naval_modele");
    sea(&mut rig);
    let wish = json!({ "name": "vedette", "example": "bateau", "model": "models/port/vedette.glb", "position": [0, 0, 0] });
    let error = rig.call("vehicle_design", wish.clone()).unwrap_err();
    assert!(error.contains("introuvable"), "{error}");
    let own = rig.assets.join("models/port/vedette.glb");
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    let glb = se_vehicle::models::kind_glb(se_vehicle::VehicleKind::Boat);
    std::fs::write(&own, &glb).unwrap();
    let id = rig.ok("vehicle_design", wish)["id"].clone();
    // Ajouter une pièce ne remplace pas son dessin.
    rig.ok(
        "vehicle_part",
        json!({ "id": id, "part": "coffre", "set": { "kind": "load", "size": [0.5, 0.3, 0.4], "mass": 40 } }),
    );
    let world = &mut rig.engine.world;
    let shown: Vec<_> = world
        .query::<(&se_vehicle::Vehicle, &se_ecs::Model3d)>()
        .iter(world)
        .map(|(_, m)| m.model.clone())
        .collect();
    assert_eq!(shown, ["models/port/vedette.glb"]);
    assert_eq!(std::fs::read(&own).unwrap(), glb);
}

#[test]
fn a_submarine_hears_holds_its_depth_and_gives_way() {
    let mut rig = Rig::new("naval_sousmarin");
    sea(&mut rig);
    let made = rig.ok(
        "vehicle_design",
        json!({ "name": "plongeur", "text": "un sous-marin", "position": [0, 0, 0] }),
    );
    assert_eq!(made["bench_passed"], true, "{}", made["bench"]);
    let id = made["id"].clone();
    let limit = num(&made["masses"]["stability"]["crush_depth_m"]);
    let depth =
        |rig: &mut Rig| num(&rig.ok("vehicle_status", json!({ "id": id }))["naval"]["depth_m"]);
    rig.ok(
        "vehicle_drive",
        json!({ "id": id, "buttons": ["throttle_down"] }),
    );
    rig.ok("step", json!({ "n": 800 }));
    rig.ok("vehicle_drive", json!({ "id": id }));
    rig.ok("step", json!({ "n": 400 }));
    let before = depth(&mut rig);
    rig.ok("step", json!({ "n": 1200 }));
    let after = depth(&mut rig);
    println!("profondeur tenue une minute : {before} puis {after} m");
    assert!(before > 5.0 && (after - before).abs() < 0.5);

    // Sonar : un canot à 400 m sur l'avant tribord.
    let boat = rig.ok(
        "vehicle_design",
        json!({ "name": "cible", "example": "bateau", "position": [200, 0, -346] }),
    );
    // Le vent l'a tourné tant qu'il était en surface : le gisement se compte depuis sa proue.
    let seen_from = |rig: &mut Rig| {
        let own = rig.ok("vehicle_status", json!({ "id": id }));
        let other = rig.ok("vehicle_status", json!({ "id": boat["id"] }));
        let gap = |i: usize| num(&other["position"][i]) - num(&own["position"][i]);
        gap(0).atan2(-gap(2)).to_degrees() + num(&own["heading_deg"])
    };
    let bearing = seen_from(&mut rig);
    let echo = rig.ok("vehicle_sonar", json!({ "id": id }));
    println!("{echo}");
    let contact = &echo["contacts"][0];
    assert_eq!(contact["id"], boat["id"]);
    assert!((num(&contact["range_m"]) - 400.0).abs() < 15.0);
    assert!((num(&contact["bearing_deg"]) - bearing).abs() < 1.0);
    let there_and_back = 2.0 * num(&contact["range_m"]) / num(&echo["sound_speed_ms"]);
    assert!((num(&contact["echo_s"]) - there_and_back).abs() < 0.011);
    // À l'arrêt, il ne fait pas de bruit ; en marche, on l'entend sans connaître sa distance.
    let quiet = rig.ok("vehicle_sonar", json!({ "id": id, "mode": "passive" }));
    assert_eq!(quiet["contacts"], json!([]), "{quiet}");
    rig.ok("vehicle_drive", json!({ "id": boat["id"], "throttle": 1 }));
    rig.ok("step", json!({ "n": 100 }));
    let noise = rig.ok("vehicle_sonar", json!({ "id": id, "mode": "passive" }));
    assert_eq!(noise["contacts"][0]["id"], boat["id"], "{noise}");
    assert!(noise["contacts"][0]["range_m"].is_null());
    let deaf = rig.call("vehicle_sonar", json!({ "id": boat["id"] }));
    assert!(deaf.unwrap_err().contains("pas de sonar"));

    // Il descend jusqu'à ce que la coque cède, juste sous la limite calculée.
    rig.ok(
        "vehicle_drive",
        json!({ "id": id, "buttons": ["throttle_down"] }),
    );
    let mut last = after;
    for _ in 0..500 {
        rig.ok("step", json!({ "n": 20 }));
        let s = rig.ok("vehicle_status", json!({ "id": id }));
        if s["flags"].to_string().contains("crashed") {
            break;
        }
        last = num(&s["naval"]["depth_m"]);
    }
    println!("limite {limit} m, dernier relevé intact à {last} m");
    assert!((last / limit - 1.0).abs() < 0.02, "{last} m pour {limit}");
}
