//! Phase 118 : une IA règle, essaie, conduit et abîme des voitures réalistes, uniquement par
//! les outils MCP, puis fait un jeu de course à la conduite réaliste.
//!
//! `SE_SHOT_DIR=dossier` enregistre la capture des neuf modèles.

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
        se_race::install(&mut engine).unwrap();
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

#[test]
fn the_bench_measures_and_tunes_a_car() {
    let mut rig = Rig::new("banc_mcp");
    // Sans rien préciser : une berline sur route sèche, à 100 km/h.
    let dry = rig.ok("vehicle_bench", json!({}));
    let stop = num(&dry["stop_m"]["measured"]);
    assert!((stop - 39.3).abs() < 3.9, "{}", dry["summary"]);
    assert!((num(&dry["stop_m"]["law"]) - 39.3).abs() < 0.2);
    let snow = rig.ok("vehicle_bench", json!({ "surface": "snow", "stops": 1 }));
    assert!(num(&snow["stop_m"]["measured"]) > 2.5 * stop);
    // Dix freinages de suite : disques brûlants, arrêt plus long.
    let stops = dry["repeated_stops"].as_array().unwrap();
    assert_eq!(stops.len(), 10);
    assert!(num(&stops[9]["disc"]) > num(&stops[0]["disc"]) + 200.0);
    assert!(num(&stops[9]["metres"]) > 1.1 * num(&stops[0]["metres"]));
    // « Mets des pneus de course » : l'IA essaie le réglage sans toucher à la scène.
    let grippy = rig.ok(
        "vehicle_bench",
        json!({ "preset": "berline", "params": { "tyre_grip": 1.3 }, "stops": 1 }),
    );
    assert!(num(&grippy["stop_m"]["measured"]) < 0.92 * stop);

    for (args, part) in [
        (json!({ "preset": "tank" }), "camion"),
        (json!({ "surface": "lave" }), "asphalt"),
        (json!({ "params": { "ailes": 2 } }), "tyre_pressure"),
        (json!({ "speed_kmh": 900 }), "20 à 250"),
    ] {
        let err = rig.call("vehicle_bench", args).unwrap_err();
        assert!(err.contains(part), "{err}");
    }
}

#[test]
fn cars_are_created_tuned_crashed_and_repaired() {
    let mut rig = Rig::new("realistes_mcp");
    let truck = rig.ok(
        "vehicle_spawn",
        json!({ "preset": "camion", "position": [0, 0, 40], "yaw": 0 }),
    )["id"]
        .clone();
    let car = rig.ok(
        "vehicle_spawn",
        json!({ "preset": "citadine", "position": [0, 0, 0], "yaw": 0 }),
    )["id"]
        .clone();
    // Un camion de 12 tonnes arrive par l'arrière.
    rig.ok("vehicle_drive", json!({ "id": truck, "throttle": 1 }));
    rig.ok("step", json!({ "n": 240 }));
    let hit = rig.ok("vehicle_status", json!({ "id": car }));
    assert!(
        num(&hit["car"]["damage_percent"]["rear"]) > 15.0,
        "{}",
        hit["car"]
    );
    assert_eq!(num(&hit["car"]["damage_percent"]["front"]), 0.0);
    let pusher = rig.ok("vehicle_status", json!({ "id": truck }));
    assert!(num(&pusher["car"]["gear"]) >= 2.0 && num(&pusher["car"]["rpm"]) > 500.0);
    assert!(num(&pusher["car"]["energy_left"]) < 250.0);

    // Réparer, annuler, refaire.
    rig.ok("vehicle_set_params", json!({ "id": car, "repair": true }));
    let new = rig.ok("vehicle_status", json!({ "id": car }));
    assert_eq!(num(&new["car"]["damage_percent"]["rear"]), 0.0);
    rig.ok("undo", json!({}));
    let old = rig.ok("vehicle_status", json!({ "id": car }));
    assert_eq!(old["car"]["damage_percent"], hit["car"]["damage_percent"]);

    // De réaliste à facile, et tous les crans entre les deux.
    let half = rig.ok(
        "vehicle_set_params",
        json!({ "id": car, "params": { "arcade": 0.5 } }),
    );
    assert_eq!(num(&half["params"]["real_car"]["arcade"]), 0.5);
    let easy = rig.ok(
        "vehicle_set_params",
        json!({ "id": car, "preset": "arcade" }),
    );
    assert!(easy["params"]["car"].is_object(), "{easy}");
    let back = rig.ok(
        "vehicle_set_params",
        json!({ "id": car, "preset": "sportive", "params": { "brake_bias": 0.55 } }),
    );
    assert!((num(&back["params"]["real_car"]["brake_bias"]) - 0.55).abs() < 1e-6);
    let err = rig
        .call("vehicle_set_params", json!({ "id": car, "preset": "tank" }))
        .unwrap_err();
    assert!(err.contains("berline") && err.contains("arcade"), "{err}");

    // Les feux, sans toucher au reste.
    let dark = rig.ok("vehicle_status", json!({ "id": car }));
    assert_eq!(dark["lights"]["beam"], "auto");
    let full = json!({ "id": car, "lights": { "beam": "high", "turn": "hazard" } });
    rig.ok("vehicle_set_params", full);
    let lit = rig.ok("vehicle_status", json!({ "id": car }));
    assert_eq!(lit["lights"]["beam"], "high");
    assert_eq!(lit["lights"]["turn"], "hazard");
    assert_eq!(lit["car"], dark["car"]);
    rig.ok("undo", json!({}));
    let again = rig.ok("vehicle_status", json!({ "id": car }));
    assert_eq!(again["lights"], dark["lights"]);
    for (lights, known) in [
        (json!({ "beam": "plein" }), "high"),
        (json!({ "horn": true }), "turn"),
    ] {
        let err = rig
            .call("vehicle_set_params", json!({ "id": car, "lights": lights }))
            .unwrap_err();
        assert!(err.contains(known), "{err}");
    }

    // Un type réutilisable, avec ses réglages.
    let made = rig.ok(
        "vehicle_create_type",
        json!({ "name": "taxi", "preset": "berline", "params": { "mass": 1550, "arcade": 0.2 } }),
    );
    assert_eq!(made["path"], "vehicles/taxi.sevehicle");
    let taxi = rig.ok(
        "vehicle_spawn",
        json!({ "type": "vehicles/taxi.sevehicle", "position": [12, 0, 0] }),
    );
    let taxi = rig.ok("vehicle_status", json!({ "id": taxi["id"] }));
    assert_eq!(taxi["type"], "taxi");
    assert!((num(&taxi["car"]["arcade"]) - 0.2).abs() < 1e-6);
}

/// Phase 156 : « crève le pneu avant gauche ».
#[test]
fn a_punctured_tyre_empties_and_pulls_the_car() {
    let mut rig = Rig::new("pneu_mcp");
    let spawn = |x: i32| json!({ "preset": "berline", "position": [x, 0, 0], "yaw": 0 });
    let healthy = rig.ok("vehicle_spawn", spawn(0))["id"].clone();
    let flat = rig.ok("vehicle_spawn", spawn(40))["id"].clone();
    let err = rig
        .call("vehicle_tyre", json!({ "id": flat, "wheel": "milieu" }))
        .unwrap_err();
    assert!(err.contains("avant gauche"), "{err}");
    let hit = rig.ok(
        "vehicle_tyre",
        json!({ "id": flat, "wheel": "avant gauche", "hole_mm": 6 }),
    );
    assert!((num(&hit["car"]["tyre_pressure_bars"][0]) - 2.4).abs() < 0.2);
    for id in [&healthy, &flat] {
        rig.ok("vehicle_drive", json!({ "id": id, "throttle": 1 }));
    }
    rig.ok("step", json!({ "n": 400 }));
    let straight = rig.ok("vehicle_status", json!({ "id": healthy }));
    let pulled = rig.ok("vehicle_status", json!({ "id": flat }));
    println!("{straight}\n{pulled}");
    assert!(num(&pulled["car"]["tyre_pressure_bars"][0]) < 1.0);
    assert!(num(&pulled["car"]["tyre_pressure_bars"][1]) > 2.3);
    let drift = |v: &Value, x: f64| num(&v["position"][0]) - x;
    assert!(drift(&straight, 0.0).abs() < 1.0);
    assert!(drift(&pulled, 40.0) < -2.0);

    let mended = rig.ok(
        "vehicle_tyre",
        json!({ "id": flat, "repair": true, "pressure": 1.2 }),
    );
    assert!((num(&mended["car"]["tyre_pressure_bars"][0]) - 1.2).abs() < 0.02);
    // Trop gonflé : il éclate.
    rig.ok(
        "vehicle_tyre",
        json!({ "id": flat, "wheel": "arrière droite", "pressure": 15 }),
    );
    rig.ok("step", json!({ "n": 2 }));
    let burst = rig.ok("vehicle_status", json!({ "id": flat }));
    assert_eq!(burst["car"]["burst_tyres"], json!([3]));
}

#[test]
fn rain_and_snow_reach_the_wheels() {
    let mut rig = Rig::new("meteo_mcp");
    let car = rig.ok(
        "vehicle_spawn",
        json!({ "preset": "berline", "position": [0, 0, 0] }),
    )["id"]
        .clone();
    rig.ok(
        "create_entity",
        json!({ "components": { "Name": "Ciel", "Environment": { "weather": "rain" } } }),
    );
    rig.ok("step", json!({ "n": 2 }));
    let status = rig.ok("vehicle_status", json!({ "id": car }));
    assert!(num(&status["car"]["road_wet"]) > 0.5, "{}", status["car"]);
}

/// « réaliste » dans la phrase suffit.
#[test]
fn a_realistic_racing_game_from_one_sentence() {
    let mut rig = Rig::new("course_realiste");
    let made = rig.ok(
        "race_create",
        json!({ "description": "un jeu de course réaliste avec 4 voitures en montagne" }),
    );
    for car in made["game"]["cars"].as_array().unwrap() {
        assert_eq!(car["handling"], "realiste", "{car}");
    }
    assert_eq!(
        made["test_drive"]["finished"], true,
        "{}",
        made["test_drive"]
    );
}

#[test]
fn the_nine_models_stand_side_by_side() {
    let mut rig = Rig::new("neuf_modeles");
    if OffscreenRenderer::new(16, 16).is_err() {
        assert!(std::env::var("SE_REQUIRE_GPU").is_err(), "pas de GPU");
        return;
    }
    rig.ok(
        "create_entity",
        json!({ "components": { "Name": "Soleil", "Transform3d": { "translation": [0, 10, 0], "rotation": [-50, 35, 0] },
                "DirectionalLight": { "intensity": 3.0 } } }),
    );
    let mut x = -13.0;
    for (name, p) in se_vehicle::PRESETS
        .map(|(name, _)| (name, se_vehicle::RealCarParams::preset(name).unwrap()))
    {
        rig.ok(
            "vehicle_spawn",
            json!({ "preset": name, "position": [x + p.width / 2.0, 0, 0], "yaw": 25 }),
        );
        x += p.width + 1.1;
    }
    rig.ok("step", json!({ "n": 20 }));
    rig.ok(
        "screenshot",
        json!({ "eye": [-2, 5.5, -19], "look_at": [0, 0.8, 0], "width": 1280, "height": 560 }),
    );
    let png = rig.png.take().unwrap();
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(PathBuf::from(dir).join("neuf_modeles.png"), &png).unwrap();
    }
    let image = ImageData::from_png_bytes(&png, "neuf_modeles").unwrap();
    let colours: std::collections::HashSet<_> = image
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| (p[0] / 32, p[1] / 32, p[2] / 32))
        .collect();
    assert!(colours.len() > 12, "{} couleurs", colours.len());
}

#[test]
fn a_car_is_compared_with_the_reference_wheel_by_wheel() {
    let mut rig = Rig::new("reference_mcp");
    // « Compare cette voiture à la référence. »
    let table = rig.ok(
        "vehicle_bench",
        json!({ "preset": "propulsion", "reference": true, "trial": "corner" }),
    );
    let lines = table["lines"].as_array().unwrap();
    assert!(table["ok"].as_bool().unwrap(), "{}", table["summary"]);
    assert!(lines.len() > 40, "{}", lines.len());
    let moments = table["trial"]["moments"].as_array().unwrap();
    assert_eq!(moments[0]["wheels"].as_array().unwrap().len(), 4);
    // Une autre voiture ne lui ressemble pas : le tableau dit où.
    let truck = rig.ok(
        "vehicle_bench",
        json!({ "preset": "camion", "reference": true }),
    );
    assert_eq!(truck["ok"], false);

    let car = rig.ok(
        "vehicle_spawn",
        json!({ "preset": "propulsion", "position": [0, 0, 0], "yaw": 0 }),
    )["id"]
        .clone();
    rig.engine.tick();
    let loads = |rig: &mut Rig| -> Vec<f64> {
        let status = rig.ok("vehicle_status", json!({ "id": car }));
        let wheels = status["wheels"].as_array().unwrap();
        wheels.iter().map(|w| num(&w["load_n"])).collect()
    };
    for _ in 0..60 {
        rig.engine.tick();
    }
    let rest = loads(&mut rig);
    for (load, expected) in rest.iter().zip([3300.0, 3300.0, 2850.0, 2850.0]) {
        assert!((load - expected).abs() < 0.03 * expected, "{rest:?}");
    }
    // Pleins gaz : l'arrière s'alourdit d'autant que l'avant s'allège.
    rig.ok("vehicle_drive", json!({ "id": car, "throttle": 1 }));
    for _ in 0..30 {
        rig.engine.tick();
    }
    let pulled = loads(&mut rig);
    assert!(
        pulled[0] < 0.9 * rest[0] && pulled[2] > 1.1 * rest[2],
        "{pulled:?}"
    );

    // Les flèches se voient, puis disparaissent.
    let status = rig.ok("vehicle_status", json!({ "id": car }));
    let at: Vec<f64> = status["position"]
        .as_array()
        .unwrap()
        .iter()
        .map(num)
        .collect();
    let mut shot = |on: bool, name: &str| {
        rig.ok("vehicle_show", json!({ "on": on }));
        rig.ok(
            "screenshot",
            json!({
                "eye": [at[0] - 5.0, at[1] + 1.0, at[2] - 2.0], "look_at": at,
                "width": 960, "height": 540,
            }),
        );
        let png = rig.png.take().unwrap();
        if let Ok(folder) = std::env::var("SE_SHOT_DIR") {
            std::fs::write(PathBuf::from(folder).join(name), &png).unwrap();
        }
        ImageData::from_png_bytes(&png, name).unwrap()
    };
    let (bare, shown) = (shot(false, "charges_non.png"), shot(true, "charges.png"));
    let seen = (0..540)
        .flat_map(|y| (0..960).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let (p, q) = (bare.pixel(x, y).unwrap(), shown.pixel(x, y).unwrap());
            (0..3).any(|k| p[k].abs_diff(q[k]) > 25)
        })
        .count();
    assert!(seen > 300, "{seen} pixels");
}

/// Phase 207 : « fais chauffer ce pneu puis donne sa courbe ».
#[test]
fn a_tyre_is_warmed_then_drawn_by_mcp() {
    let mut rig = Rig::new("banc_pneu");
    let out = rig.ok("tyre_bench", json!({ "test": "angle", "heat_seconds": 15 }));
    let warm = &out["setting"]["warmth"];
    assert!(
        num(&warm["skin"]) > 60.0 && num(&warm["core"]) < 40.0,
        "{warm}"
    );
    assert!(out["heating"].as_array().unwrap().len() >= 15);
    assert!(out["curve"]["engine"].as_array().unwrap().len() > 15);
    let png = rig.png.take().unwrap();
    assert!(ImageData::from_png_bytes(&png, "banc").unwrap().width() > 600);
    if let Ok(folder) = std::env::var("SE_SHOT_DIR") {
        std::fs::write(PathBuf::from(folder).join("banc_pneu.png"), &png).unwrap();
    }
    for test in ["temperature", "load", "pressure", "heat", "slip"] {
        rig.ok("tyre_bench", json!({ "test": test, "preset": "sportive" }));
        assert!(rig.png.take().is_some(), "{test}");
    }
    let road = rig.ok("tyre_bench", json!({ "test": "road" }));
    assert_eq!(road["routes"].as_array().unwrap().len(), 6);
    let err = rig
        .call("tyre_bench", json!({ "test": "vent" }))
        .unwrap_err();
    assert!(err.contains("temperature") && err.contains("road"), "{err}");
}

/// Phase 207 : pneu mesuré monté en un geste, usé, blessé, et vu à l'écran.
#[test]
fn a_measured_tyre_is_fitted_marked_and_seen() {
    let mut rig = Rig::new("pneu_mesure");
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../demos/piste-essais/assets");
    for file in ["models/voitures/cevenne.glb", "vehicles/cevenne.sevehicle"] {
        let to = rig.assets.join(file);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(demo.join(file), to).unwrap();
    }
    let car = rig.ok(
        "vehicle_spawn",
        json!({ "type": "vehicles/cevenne.sevehicle", "position": [0, 0, 0] }),
    )["id"]
        .clone();
    let err = rig
        .call("vehicle_tyre", json!({ "id": car, "bulge": 0.5 }))
        .unwrap_err();
    assert!(err.contains("measured: true"), "{err}");
    let before = rig.ok("vehicle_status", json!({ "id": car }));
    assert_eq!(before["car"]["measured_tyres"], Value::Null);
    rig.ok("step", json!({ "n": 30 }));
    let fitted = rig.ok("vehicle_tyre", json!({ "id": car, "measured": true }));
    assert_eq!(fitted["car"]["burst_tyres"], json!([]));
    rig.ok("step", json!({ "n": 30 }));
    let status = rig.ok("vehicle_status", json!({ "id": car }));
    assert!(
        status["car"]["measured_tyres"]["core_c"].is_array(),
        "{status}"
    );

    let draws = OffscreenRenderer::new(16, 16).is_ok();
    if !draws {
        assert!(std::env::var("SE_REQUIRE_GPU").is_err(), "pas de GPU");
    } else {
        rig.ok(
            "create_entity",
            json!({ "components": { "Name": "Soleil", "Transform3d": { "translation": [0, 10, 0], "rotation": [-40, -60, 0] },
                    "DirectionalLight": { "intensity": 3.0 } } }),
        );
    }
    let at: Vec<f64> = status["position"]
        .as_array()
        .unwrap()
        .iter()
        .map(num)
        .collect();
    let shot = |rig: &mut Rig, name: &str| {
        if !draws {
            return None;
        }
        rig.ok(
            "screenshot",
            json!({
                "eye": [at[0] - 2.2, 0.3, at[2] - 1.9], "look_at": [at[0] - 0.8, 0.27, at[2] - 1.35],
                "width": 960, "height": 540,
            }),
        );
        let png = rig.png.take().unwrap();
        if let Ok(folder) = std::env::var("SE_SHOT_DIR") {
            std::fs::write(PathBuf::from(folder).join(name), &png).unwrap();
        }
        Some(ImageData::from_png_bytes(&png, name).unwrap())
    };
    let gap = |a: &Option<ImageData>, b: &Option<ImageData>| {
        let (Some(a), Some(b)) = (a, b) else {
            return usize::MAX;
        };
        let pairs = a.rgba().iter().zip(b.rgba());
        pairs.filter(|(p, q)| p.abs_diff(**q) > 20).count()
    };
    rig.ok("vehicle_tyre", json!({ "id": car, "measured": false }));
    let plain = shot(&mut rig, "pneu_origine.png");
    rig.ok("vehicle_tyre", json!({ "id": car, "measured": true }));
    let round = shot(&mut rig, "pneu_mesure.png");
    assert!(gap(&plain, &round) > 100, "le flanc ne s'écrase pas");
    rig.ok(
        "vehicle_tyre",
        json!({ "id": car, "wheel": "avant gauche", "bulge": 0.9, "flat_mm": 6, "wear": 1 }),
    );
    let hurt = shot(&mut rig, "pneu_hernie.png");
    assert!(gap(&round, &hurt) > 300, "la hernie ne se voit pas");
    rig.ok(
        "vehicle_tyre",
        json!({ "id": car, "wheel": "avant gauche", "repair": true, "pressure": 0.0 }),
    );
    rig.ok("step", json!({ "n": 20 }));
    let flat = shot(&mut rig, "pneu_plat.png");
    assert!(gap(&round, &flat) > 300, "le pneu à plat ne se voit pas");
}
