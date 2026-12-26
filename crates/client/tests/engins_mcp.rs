//! Phase 167, uniquement par les outils MCP : une moto penche comme le dit la loi, une
//! remorque chargée à l'arrière se met à osciller, un train de vingt wagons s'arrête sur la
//! distance calculée ; une pelle lève sa charge et bascule quand elle est trop lourde.
//!
//! `SE_SHOT_DIR=dossier` enregistre les captures.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::{OffscreenRenderer, TextureFilter};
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
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_terrain::install_terrain_solids(&mut engine, assets.clone()).unwrap();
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
        let assets = self.assets.clone();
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
        let mut out = Value::Null;
        for c in rx.try_recv().unwrap()? {
            match c {
                ToolContent::Text(t) => {
                    out = serde_json::from_str(&t).unwrap_or(Value::String(t));
                }
                ToolContent::Json(v) => out = v,
                ToolContent::Png(p) => self.png = Some(p),
            }
        }
        Ok(out)
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"))
    }

    fn steps(&mut self, count: u32) {
        self.ok("step", json!({ "n": count }));
    }

    /// Champ de terre plat de 160 m, cuit et éclairé.
    fn field(&mut self) {
        self.ok(
            "terrain_create",
            json!({ "path": "terrains/champ.seterrain", "recipe": { "size": [160, 160], "resolution": 0.5, "seed": 1, "base_height": 0, "roughness": 0, "water_level": -50 } }),
        );
        self.ok(
            "terrain_bake",
            json!({ "path": "terrains/champ.seterrain", "chunk_size": 32 }),
        );
        self.steps(1);
    }

    fn status(&mut self, id: &Value) -> Value {
        self.ok("vehicle_status", json!({ "id": id }))
    }

    /// Mesure du banc dont le nom contient `name` : (mesuré, attendu).
    fn measure(&mut self, args: Value, name: &str) -> (f64, f64) {
        let bench = self.ok("vehicle_bench", args);
        for line in bench["lines"].as_array().unwrap() {
            println!("  {}", line.as_str().unwrap());
        }
        let checks = bench["checks"].as_array().unwrap();
        let check = checks
            .iter()
            .find(|c| c["name"].as_str().unwrap().contains(name))
            .unwrap_or_else(|| panic!("« {name} » absent : {checks:?}"));
        assert_eq!(check["ok"], json!(true), "{check}");
        (num(&check["measured"]), num(&check["expected"]))
    }

    /// Capture depuis `eye` vers `target`, si la machine sait dessiner.
    fn shot(&mut self, name: &str, eye: [f32; 3], target: [f32; 3]) {
        let Ok(dir) = std::env::var("SE_SHOT_DIR") else {
            return;
        };
        if OffscreenRenderer::new(16, 16).is_err() {
            return;
        }
        let (dx, dy, dz) = (target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]);
        let pitch = dy.atan2(dx.hypot(dz)).to_degrees();
        let yaw = (-dx).atan2(-dz).to_degrees();
        let camera = self.ok(
            "create_entity",
            json!({ "components": { "Name": "Vue", "Transform3d": { "translation": eye, "rotation": [pitch, yaw, 0] }, "Camera3d": { "fov": 45 } } }),
        );
        self.ok("screenshot", json!({ "width": 1600, "height": 900 }));
        std::fs::create_dir_all(&dir).unwrap();
        let png = self.png.take().unwrap();
        std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), png).unwrap();
        self.ok(
            "delete_entity",
            json!({ "id": camera["id"], "confirm": true }),
        );
    }

    /// Soleil et sol, pour les captures.
    fn scenery(&mut self) {
        self.ok(
            "create_entity",
            json!({ "components": { "Name": "Soleil", "Transform3d": { "translation": [0, 10, 0], "rotation": [-45, 35, 0] },
                    "DirectionalLight": { "intensity": 3.0 } } }),
        );
        self.ok(
            "create_entity",
            json!({ "components": { "Name": "Sol", "Transform3d": { "translation": [0, -0.01, 0], "scale": [4000, 1, 4000] },
                    "Model3d": { "model": "@plan", "tint": [0.12, 0.13, 0.1, 1] } } }),
        );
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

fn spot(v: &Value) -> [f32; 3] {
    let p = v["position"].as_array().unwrap();
    [0, 1, 2].map(|i| num(&p[i]) as f32)
}

#[test]
fn a_motorcycle_leans_as_the_law_says() {
    let mut rig = Rig::new("engins_moto");
    rig.scenery();
    let bike = rig.ok(
        "vehicle_design",
        json!({ "name": "routiere", "text": "une moto", "position": [0, 0, 0] }),
    )["id"]
        .clone();
    // Critère : à 15 m/s sur un cercle de 30 m, environ 37°, à 2° près.
    let (lean, law) = rig.measure(json!({ "id": bike }), "cercle de 30 m");
    assert!((law - 37.4).abs() < 0.2, "{law}");
    assert!((lean - law).abs() < 2.0, "{lean}° pour {law}°");

    // Puis dans la partie, au clavier : l'inclinaison suit la vitesse et le virage réels.
    rig.ok("vehicle_drive", json!({ "id": bike, "throttle": 1 }));
    while num(&rig.status(&bike)["speed_ms"]) < 15.0 {
        rig.steps(2);
    }
    rig.ok("vehicle_drive", json!({ "id": bike, "steer": 1 }));
    rig.steps(30);
    let before = rig.status(&bike);
    rig.steps(4);
    let after = rig.status(&bike);
    let turn = (num(&before["heading_deg"]) - num(&after["heading_deg"])).rem_euclid(360.0);
    let speed = 0.5 * (num(&before["speed_ms"]) + num(&after["speed_ms"]));
    let law = (speed * turn.to_radians() / 0.2 / 9.81).atan().to_degrees();
    let lean = 0.5 * (num(&before["lean_deg"]) + num(&after["lean_deg"]));
    println!("en jeu : {lean:.1}° à {speed:.1} m/s, loi {law:.1}°");
    assert!(lean > 25.0 && (lean - law).abs() < 4.0, "{lean} pour {law}");
    let [x, y, z] = spot(&after);
    rig.shot("moto-virage", [x + 1.8, y + 0.9, z - 3.2], [x, y + 0.3, z]);

    // Trop d'accélération et le poids en arrière : la roue avant se lève.
    let sport = rig.ok(
        "vehicle_design",
        json!({ "name": "cabreuse", "example": "moto-sport", "assist": 0, "position": [40, 0, 0] }),
    )["id"]
        .clone();
    rig.ok(
        "vehicle_drive",
        json!({ "id": sport, "throttle": 1, "buttons": ["throttle_up"] }),
    );
    let mut most = 0.0f64;
    let mut shown = false;
    for _ in 0..40 {
        rig.steps(1);
        let s = rig.status(&sport);
        most = most.max(num(&s["wheelie_deg"]));
        if most > 20.0 && !shown {
            shown = true;
            let [x, y, z] = spot(&s);
            rig.shot(
                "moto-roue-arriere",
                [x + 3.6, y + 0.5, z - 0.8],
                [x, y + 0.2, z],
            );
        }
    }
    println!("cabrage : {most:.0}°");
    assert!(most > 15.0, "{most}");
}

#[test]
fn a_trailer_loaded_at_the_back_sways() {
    let mut rig = Rig::new("engins_remorque");
    rig.scenery();
    let load = |z: f64| json!([{ "example": "remorque", "parts": { "chargement": { "position": [0, 0.25, z], "mass": 500 } } }]);
    let car = rig.ok(
        "vehicle_design",
        json!({ "name": "attelage", "example": "berline", "trailers": load(-0.3), "position": [0, 0, 0] }),
    );
    let id = car["id"].clone();
    println!("bien chargée : {}", car["trailers"]);
    assert!(
        car["trailers"][0]["weight_on_hitch_percent"]
            .as_f64()
            .unwrap()
            > 5.0
    );
    let (good, _) = rig.measure(json!({ "id": id }), "stable");
    assert!(good > 80.0);

    // Critère : trop chargée à l'arrière, elle se met à osciller.
    let bad = rig.ok(
        "vehicle_trailers",
        json!({ "id": id, "trailers": load(1.0) }),
    );
    println!("mal chargée : {}", bad["trailers"]);
    assert!(
        bad["trailers"][0]["weight_on_hitch_percent"]
            .as_f64()
            .unwrap()
            < 0.0
    );
    let limit = num(&bad["trailers"][0]["sway_speed_kmh"]);
    assert!(!bad["advice"].as_array().unwrap().is_empty());
    let (measured, law) = rig.measure(json!({ "id": id }), "osciller");
    println!("oscille dès {measured:.0} km/h, loi {law:.0}");
    assert!((limit - law).abs() < 1.0);

    // Dans la partie : la même secousse au volant s'amortit en dessous, grandit au-dessus.
    let swing = |rig: &mut Rig, goal: f64| -> (f64, f64) {
        rig.ok("vehicle_drive", json!({ "id": id, "throttle": 1 }));
        for _ in 0..600 {
            if num(&rig.status(&id)["speed_kmh"]) >= goal {
                break;
            }
            rig.steps(1);
        }
        let mut angles = Vec::new();
        for i in 0..240 {
            let fast = num(&rig.status(&id)["speed_kmh"]) >= goal;
            rig.ok(
                "vehicle_drive",
                json!({ "id": id, "throttle": i32::from(!fast), "steer": i32::from(i < 5) }),
            );
            rig.steps(1);
            angles.push(num(&rig.status(&id)["trailers"][0]["yaw_deg"]).abs());
            if angles.last().is_some_and(|a| *a > 25.0) {
                break;
            }
        }
        let most = |skip: usize, count: usize| {
            let slice = angles.iter().skip(skip).take(count);
            slice.copied().fold(0.0, f64::max)
        };
        // Juste après la secousse, puis à la fin (ou quand elle part en travers).
        let end = angles.len().saturating_sub(60);
        (most(6, 20), most(end, 60))
    };
    let (early, late) = swing(&mut rig, limit * 0.6);
    println!("sous la limite : {early:.1}° puis {late:.1}°");
    assert!(late < 0.6 * early, "{early} puis {late}");
    let (early, late) = swing(&mut rig, limit * 1.35);
    println!("au-dessus : {early:.1}° puis {late:.1}°");
    assert!(late > 25.0, "{early} puis {late}");
    let [x, y, z] = spot(&rig.status(&id));
    rig.shot(
        "remorque-oscille",
        [x + 4.0, y + 7.0, z + 11.0],
        [x, y, z + 2.0],
    );
}

#[test]
fn a_train_of_twenty_cars_stops_where_computed() {
    let mut rig = Rig::new("engins_train");
    rig.scenery();
    let rails = rig.ok(
        "vehicle_rails",
        json!({ "points": [[0, 700], [0, 0], [0, -1200], [60, -2000], [260, -2800]], "name": "Ligne" }),
    );
    println!("{rails}");
    let train = rig.ok(
        "vehicle_design",
        json!({ "name": "fret", "example": "train", "trailers": [{ "example": "wagon", "count": 20 }], "position": [4, 0, 200] }),
    );
    let id = train["id"].clone();
    assert_eq!(train["trailers"]["wagons"], json!(20));
    assert_eq!(rig.status(&id)["train"]["on_rail"], json!(true));
    // Critère : arrêt sur la distance calculée, à 10 % près, au banc...
    let (stop, law) = rig.measure(json!({ "id": id, "speed_kmh": 80 }), "arrêt");
    assert!((stop / law - 1.0).abs() < 0.1, "{stop} m pour {law}");

    // ... et dans la partie, sur la voie tracée.
    rig.ok("vehicle_drive", json!({ "id": id, "throttle": 1 }));
    for _ in 0..400 {
        if num(&rig.status(&id)["speed_kmh"]) >= 60.0 {
            break;
        }
        rig.steps(10);
    }
    let from = rig.status(&id);
    rig.ok(
        "vehicle_drive",
        json!({ "id": id, "throttle": -1, "buttons": ["handbrake"] }),
    );
    let [x, y, z] = spot(&from);
    rig.shot(
        "train",
        [x + 11.0, y + 4.0, z - 22.0],
        [x, y + 1.0, z + 8.0],
    );
    for _ in 0..200 {
        if num(&rig.status(&id)["speed_ms"]) < 0.05 {
            break;
        }
        rig.steps(10);
    }
    let there = rig.status(&id);
    let run = num(&there["train"]["distance_m"]) - num(&from["train"]["distance_m"]);
    // La loi du banc, à la vitesse réelle du début du freinage.
    let speed = num(&from["speed_kmh"]);
    let (_, law) = rig.measure(json!({ "id": id, "speed_kmh": speed }), "arrêt");
    println!("en jeu : {run:.0} m depuis {speed:.0} km/h, loi {law:.0} m");
    assert!((run.abs() / law - 1.0).abs() < 0.1, "{run} pour {law}");
}

#[test]
fn a_train_takes_the_switch_it_is_sent_to() {
    let mut rig = Rig::new("engins_aiguillage");
    rig.scenery();
    let line = rig.ok(
        "vehicle_rails",
        json!({ "points": [[0, 500], [0, 0], [0, -900]], "name": "Ligne" }),
    )["id"]
        .clone();
    let side = rig.ok(
        "vehicle_rails",
        json!({ "siding_of": line, "position": [0, 60], "length": 420, "right": true }),
    );
    let switches = side["switches"].as_array().unwrap();
    assert_eq!(switches.len(), 2, "{side}");
    assert_eq!(switches[0]["side"], json!("droite"), "{side}");
    let error = rig
        .call("vehicle_switch", json!({ "id": line }))
        .unwrap_err();
    assert!(error.contains("6 m"), "{error}");
    let set = rig.ok("vehicle_switch", json!({ "id": side["id"] }));
    assert_eq!(set["open"], json!(true));

    let train = rig.ok(
        "vehicle_design",
        json!({ "name": "omnibus", "example": "train", "trailers": [{ "example": "wagon", "count": 6 }], "position": [0, 0, 110] }),
    );
    let id = train["id"].clone();
    rig.ok("vehicle_drive", json!({ "id": id, "throttle": 1 }));
    let mut out = 0.0f32;
    let mut shot = false;
    for _ in 0..400 {
        rig.steps(5);
        let status = rig.status(&id);
        let [x, y, z] = spot(&status);
        out = out.max(x);
        assert_eq!(status["train"]["on_rail"], json!(true));
        if z < -45.0 && !shot {
            shot = true;
            rig.shot("aiguillage", [-9.0, y + 9.0, 75.0], [2.0, y, 5.0]);
            rig.shot(
                "evitement",
                [x + 9.0, y + 5.0, z - 28.0],
                [x - 1.0, y, z + 20.0],
            );
        }
        if z < -420.0 {
            break;
        }
    }
    let [x, _, z] = spot(&rig.status(&id));
    println!("écart le plus grand {out:.2} m, revenu à {x:.2} m en z = {z:.0}");
    assert!((out - 5.0).abs() < 0.2, "{out}");
    assert!(x.abs() < 0.1 && z < -420.0, "{x} {z}");
}

#[test]
fn an_excavator_lifts_until_it_tips() {
    let mut rig = Rig::new("engins_pelle");
    rig.scenery();
    let id = rig.ok(
        "vehicle_design",
        json!({ "name": "pelle", "text": "une pelleteuse", "position": [0, 0, 0], "yaw": 30 }),
    )["id"]
        .clone();
    rig.measure(json!({ "id": id }), "basculement");
    let arm = rig.ok(
        "vehicle_arm",
        json!({ "id": id, "angles": { "flèche": 5, "tourelle": 60 }, "payload": 1500 }),
    );
    assert!(num(&arm["lift_limit_kg"]) > 1500.0, "{arm}");
    let error = rig
        .call(
            "vehicle_arm",
            json!({ "id": id, "angles": { "flèche": 80 } }),
        )
        .unwrap_err();
    assert!(error.contains("vérins"), "{error}");
    let error = rig
        .call("vehicle_arm", json!({ "id": id, "angles": { "aile": 8 } }))
        .unwrap_err();
    assert!(error.contains("balancier"), "{error}");
    rig.steps(60);
    let calm = rig.status(&id);
    assert!(num(&calm["pitch_deg"]).abs() < 6.0, "{calm}");
    rig.shot("pelleteuse", [9.0, 3.5, 8.5], [-1.5, 1.6, -1.0]);
    // Frein à main et avancer : la flèche monte.
    rig.ok(
        "vehicle_drive",
        json!({ "id": id, "throttle": 1, "buttons": ["handbrake"] }),
    );
    rig.steps(10);
    let up = rig.status(&id);
    assert!(num(&up["arm"]["links_deg"][0]) > num(&calm["arm"]["links_deg"][0]) + 2.0);
    // Beaucoup trop lourd, bras devant : elle pique du nez.
    rig.ok("vehicle_drive", json!({ "id": id }));
    rig.ok(
        "vehicle_arm",
        json!({ "id": id, "angles": { "tourelle": 0, "flèche": 0 }, "payload": 14000 }),
    );
    rig.steps(60);
    let tipped = num(&rig.status(&id)["pitch_deg"]);
    println!("14 tonnes au bout : {tipped:.0}°");
    assert!(tipped < -5.0, "{tipped}");
    // Tout s'annule.
    rig.ok("undo", json!({}));

    // Les autres engins, pour la photo.
    for (i, name) in [
        "bulldozer",
        "chargeuse",
        "quad",
        "camion-remorque",
        "voiture-caravane",
    ]
    .iter()
    .enumerate()
    {
        let made = rig.ok(
            "vehicle_design",
            json!({ "name": name, "example": name, "position": [20.0 + 6.5 * i as f32, 0, 0], "yaw": 20 }),
        );
        assert_eq!(made["bench_passed"], json!(true), "{made}");
    }
    rig.shot("engins", [34.0, 7.0, -21.0], [34.0, 0.5, 0.0]);
    for (i, name) in ["moto", "moto-sport", "moto-cross", "scooter", "velo", "vtt"]
        .iter()
        .enumerate()
    {
        let made = rig.ok(
            "vehicle_design",
            json!({ "name": name, "example": name, "position": [2.0 * i as f32, 0, 60], "yaw": 50 }),
        );
        assert_eq!(made["bench_passed"], json!(true), "{made}");
    }
    rig.shot("deux-roues", [5.0, 2.0, 53.0], [5.0, 0.5, 60.0]);
}

/// Hauteur ajoutée au terrain par les engins, et volumes (creusé, bilan) en m³.
fn worn(rig: &mut Rig) -> (f32, f32, f64, f64) {
    let world = &mut rig.engine.world;
    let wear = world
        .query::<&se_terrain::TerrainWear>()
        .iter(world)
        .next()
        .cloned()
        .unwrap_or_default();
    let (low, high) = wear.extremes();
    (low, high, wear.dug(), wear.balance())
}

#[test]
fn an_excavator_digs_a_hole_and_makes_a_heap() {
    let mut rig = Rig::new("engins_godet");
    rig.field();
    let id = rig.ok(
        "vehicle_design",
        json!({ "name": "pelle", "text": "une pelleteuse", "position": [0, 0, 0] }),
    )["id"]
        .clone();
    rig.steps(20);
    let load = |rig: &mut Rig| num(&rig.status(&id)["arm"]["soil_kg"]);
    let mut heap = 0.0;
    for (bite, side) in [(0, -80.0), (1, -80.0)] {
        // Bras tendu, dents au sol, puis le balancier ramène la terre vers la cabine.
        aim(&mut rig, &id, &[0.0, 0.0, 25.0, 30.0]);
        aim(&mut rig, &id, &[0.0, -26.0, 25.0, 10.0]);
        aim(&mut rig, &id, &[0.0, -30.0, -8.0, 0.0]);
        aim(&mut rig, &id, &[0.0, -24.0, -20.0, -50.0]);
        let kg = load(&mut rig);
        let (low, _, dug, balance) = worn(&mut rig);
        println!("godet {bite} : {kg:.0} kg, creusé {dug:.2} m³, fond {low:.2} m");
        assert!(kg > 700.0, "{kg}");
        assert!(
            (balance + kg / 1650.0 - heap).abs() < 0.01,
            "{balance} {kg} {heap}"
        );
        if bite == 0 {
            rig.shot("pelle-godet-plein", [6.0, 2.2, -8.5], [0.0, 0.6, -4.0]);
        }
        aim(&mut rig, &id, &[side, 5.0, -20.0, -50.0]);
        aim(&mut rig, &id, &[side, 5.0, -10.0, 60.0]);
        rig.steps(30);
        assert!(load(&mut rig) < 60.0);
        heap = worn(&mut rig).3 + load(&mut rig) / 1650.0;
        assert!(heap.abs() < 0.01, "terre perdue : {heap} m³");
        heap = 0.0;
    }
    rig.steps(40);
    let (low, high, dug, _) = worn(&mut rig);
    println!("trou de {low:.2} m, tas de {high:.2} m, {dug:.2} m³ déplacés");
    assert!(
        low < -0.4 && low > -2.0 && high > 0.3 && dug > 0.9,
        "{low} {high} {dug}"
    );
    aim(&mut rig, &id, &[-30.0, 5.0, -10.0, -20.0]);
    rig.shot("pelle-trou-et-tas", [9.0, 6.0, -11.0], [2.0, 0.0, -3.0]);
}

/// Amène tourelle et segments aux angles `goal` (degrés) avec les commandes du conducteur.
fn aim(rig: &mut Rig, id: &Value, goal: &[f64]) {
    for _ in 0..200 {
        let s = rig.status(id);
        let now = std::iter::once(&s["arm"]["slew_deg"])
            .chain(s["arm"]["links_deg"].as_array().unwrap())
            .map(num);
        let mut ask: Vec<i32> = (goal.iter().zip(now))
            .map(|(g, n)| {
                if (g - n).abs() < 1.6 {
                    0
                } else {
                    (g - n).signum() as i32
                }
            })
            .collect();
        ask.resize(4, 0);
        let mut buttons = vec!["handbrake"];
        match ask[2] {
            1 => buttons.push("throttle_up"),
            -1 => buttons.push("throttle_down"),
            _ => {}
        }
        match ask[3] {
            1 => buttons.push("yaw_left"),
            -1 => buttons.push("yaw_right"),
            _ => {}
        }
        rig.ok(
            "vehicle_drive",
            json!({ "id": id, "throttle": ask[1], "steer": -ask[0], "buttons": buttons }),
        );
        if ask.iter().all(|a| *a == 0) {
            return;
        }
        rig.steps(1);
    }
    println!("bras calé avant {goal:?} : {}", rig.status(id)["arm"]);
}

#[test]
fn a_bulldozer_pushes_and_a_loader_carries() {
    let mut rig = Rig::new("engins_lame");
    rig.field();
    let mut build = |text: &str, x: f32, z: f32| {
        rig.ok(
            "vehicle_design",
            json!({ "name": text, "example": text, "position": [x, 0, z] }),
        )["id"]
            .clone()
    };
    let dozer = build("bulldozer", 0.0, 10.0);
    let loader = build("chargeuse", 14.0, 10.0);
    rig.steps(20);
    let drive = |rig: &mut Rig, id: &Value, way: i32, ticks: u32| {
        rig.ok("vehicle_drive", json!({ "id": id, "throttle": way }));
        rig.steps(ticks);
        let s = rig.status(id);
        println!(
            "{way} : z {} {} {} km/h {:?}",
            s["position"][2],
            s["arm"],
            s["speed_kmh"],
            worn(rig)
        );
        num(&s["arm"]["soil_kg"])
    };
    // Lame 20 cm sous l'herbe, puis tout droit.
    aim(&mut rig, &dozer, &[0.0, -10.0]);
    drive(&mut rig, &dozer, 1, 30);
    drive(&mut rig, &dozer, 1, 30);
    let pushed = drive(&mut rig, &dozer, 1, 40);
    let s = rig.status(&dozer);
    assert!(pushed > 2000.0, "{pushed}");
    let z = spot(&s)[2];
    assert!(z < 5.0, "bloqué à {z}");
    rig.shot("bouteur", [8.0, 4.0, z - 9.0], [0.0, 0.3, z - 1.0]);
    aim(&mut rig, &dozer, &[0.0, 18.0]);
    rig.steps(40);
    drive(&mut rig, &dozer, -1, 60);
    drive(&mut rig, &dozer, 0, 10);
    let (low, high, dug, balance) = worn(&mut rig);
    println!("bouteur : tranchée {low:.2} m, tas {high:.2} m, {dug:.2} m³");
    assert!(
        balance.abs() < 0.02 && low < -0.1 && high > 0.3,
        "{low} {high} {balance}"
    );

    // Godet à plat, dents dans l'herbe ; il se remplit, puis lève.
    aim(&mut rig, &loader, &[0.0, -10.0, -6.0]);
    drive(&mut rig, &loader, 1, 30);
    drive(&mut rig, &loader, 1, 30);
    aim(&mut rig, &loader, &[0.0, -8.0, 30.0]);
    aim(&mut rig, &loader, &[0.0, 40.0, 10.0]);
    let carried = drive(&mut rig, &loader, 0, 10);
    assert!(carried > 1000.0, "{carried}");
    let [x, _, z] = spot(&rig.status(&loader));
    rig.shot("chargeuse", [x + 8.0, 3.5, z - 9.0], [x, 1.5, z - 1.0]);
    aim(&mut rig, &loader, &[0.0, 40.0, -90.0]);
    aim(&mut rig, &loader, &[0.0, 30.0, -90.0]);
    rig.steps(40);
    let left = num(&rig.status(&loader)["arm"]["soil_kg"]);
    let balance = worn(&mut rig).3;
    println!("reste {left} kg, bilan {balance:.3} m³");
    assert!(left < 60.0 && (balance + left / 1650.0).abs() < 0.02);
}

/// Phase 176 : « une pelle creuse un trou » dans un sol de sable, sans en créer ni en perdre.
#[test]
fn an_excavator_digs_in_loose_sand() {
    let mut rig = Rig::new("engins_sable");
    se_grains::install_loose_ground(&mut rig.engine);
    rig.field();
    rig.ok(
        "loose_ground",
        json!({ "position": [0, 0, 0], "size": [20, 20], "depth": 0.8, "soil": "sand" }),
    );
    rig.steps(2);
    let id = rig.ok(
        "vehicle_design",
        json!({ "name": "pelle", "text": "une pelleteuse", "position": [0, 0.8, 0] }),
    )["id"]
        .clone();
    rig.steps(40);
    // Volume de sable : au sol, et dans le godet.
    let sand = |rig: &mut Rig| {
        let state = rig.ok("loose_state", json!({}));
        let density = f64::from(se_grains::Soil::of(se_ecs::SoilKind::Sand).density);
        let kg = num(&rig.status(&id)["arm"]["soil_kg"]);
        let ground = state["grounds"][0]["mass_kg"].as_f64().unwrap() / density;
        (ground, kg)
    };
    let (before, _) = sand(&mut rig);
    aim(&mut rig, &id, &[0.0, 0.0, 25.0, 30.0]);
    aim(&mut rig, &id, &[0.0, -26.0, 25.0, 10.0]);
    aim(&mut rig, &id, &[0.0, -30.0, -8.0, 0.0]);
    aim(&mut rig, &id, &[0.0, -24.0, -20.0, -50.0]);
    let (dug, kg) = sand(&mut rig);
    println!("godet : {kg:.0} kg, sol {before:.3} puis {dug:.3} m³");
    assert!(kg > 400.0, "{kg}");
    assert!((dug + kg / 1650.0 - before).abs() < 0.01);
    assert!(
        worn(&mut rig).2 < 0.05,
        "le terrain dessous n'est pas entamé"
    );
    aim(&mut rig, &id, &[0.0, 20.0, -20.0, -50.0]);
    aim(&mut rig, &id, &[-80.0, 20.0, -20.0, -50.0]);
    aim(&mut rig, &id, &[-80.0, 20.0, -10.0, 60.0]);
    rig.steps(40);
    let (after, kg) = sand(&mut rig);
    println!(
        "vidé : {kg:.0} kg, sol {after:.3} m³, terrain {:?}",
        worn(&mut rig)
    );
    assert!(kg < 60.0);
    assert!((after + kg / 1650.0 - before).abs() < 0.01);
    rig.shot("pelle-sable", [9.0, 5.0, -10.0], [2.0, 0.3, -2.5]);
}
