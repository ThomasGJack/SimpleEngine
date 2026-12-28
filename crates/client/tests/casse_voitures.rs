//! Voitures cassées à l'écran : tôle pliée, vitres, pièces qui pendent et qui tombent, feu.
//!
//! Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`. `SE_SHOT_DIR=dossier` enregistre les images,
//! `SE_CAR_MODELS=dossier` prend d'autres voitures.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::{ImageData, TextureFilter};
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
    /// Un sol de béton sous un soleil de fin de matinée ; `None` sans GPU.
    fn new(name: &str) -> Option<Self> {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics_components(&mut engine.registry).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_audio::register_audio_components(&mut engine.registry).unwrap();
        se_destruction::register_destruction_components(&mut engine.registry).unwrap();
        se_liquid::install_liquids(&mut engine);
        se_destruction::install_physics_with_destruction(
            &mut engine,
            se_physics::Physics3dConfig::default(),
        );
        se_vehicle::install(&mut engine).unwrap();
        let root =
            std::env::temp_dir().join(format!("se-casse-voitures-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut s = Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Nearest),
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
            json!({ "components": { "Environment": { "time_of_day": 10.5, "season": "summer" } } }),
        );
        let ground = s.json(
            "create_entity",
            json!({ "components": {
                "Name": "sol",
                "Transform3d": { "translation": [0, -0.5, 0], "scale": [60, 1, 60] },
                "Model3d": { "model": "@cube" },
                "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } },
                "RigidBody3d": { "kind": "fixed" }
            } }),
        );
        s.json(
            "matter_apply",
            json!({ "id": ground["id"], "material": "asphalt" }),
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

    fn step(&mut self, ticks: u32) {
        self.call("step", json!({ "n": ticks })).unwrap();
    }

    fn shot(&mut self, name: &str, eye: [f32; 3], at: [f32; 3]) -> ImageData {
        let size = if std::env::var("SE_SHOT_DIR").is_ok() {
            [1280, 720]
        } else {
            [480, 270]
        };
        let args = json!({ "width": size[0], "height": size[1], "eye": eye, "look_at": at });
        let png = self
            .call("screenshot", args)
            .unwrap()
            .into_iter()
            .find_map(|c| match c {
                ToolContent::Png(bytes) => Some(bytes),
                _ => None,
            })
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
    let pairs = a.iter().zip(b);
    let n = pairs.len();
    pairs.filter(|p| far(*p)).count() as f32 / n as f32
}

/// Voitures du jeu de démonstration, découpées en pièces nommées ; à défaut, la berline du
/// moteur, d'un seul bloc.
fn cars(root: &Path) -> Vec<String> {
    let dir = std::env::var_os("SE_CAR_MODELS").map_or_else(
        || {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../demos/dernier-virage/assets/models/voitures")
        },
        PathBuf::from,
    );
    let named = ["orvane", "molosse", "lisiere"].map(|n| format!("{n}.glb"));
    if named.iter().all(|n| dir.join(n).exists()) {
        for n in &named {
            std::fs::copy(dir.join(n), root.join(n)).unwrap();
        }
        named.to_vec()
    } else {
        vec!["models/vehicles/berline.glb".to_owned(); 3]
    }
}

fn park(s: &mut Session, model: &str, x: f32, yaw: f32) -> Value {
    let car = s.json(
        "vehicle_spawn",
        json!({ "preset": "berline", "position": [x, 0, 0], "yaw": yaw }),
    );
    let id = car["id"].clone();
    s.json(
        "set_component",
        json!({ "id": id, "component": "Model3d", "value": { "model": model } }),
    );
    id
}

#[test]
fn a_crash_bends_the_drawn_car_and_a_repair_undoes_it() {
    let Some(mut s) = Session::new("trois") else {
        return;
    };
    let models = cars(&s.root);
    let ids: Vec<Value> = (0..3)
        .map(|i| park(&mut s, &models[i], (i as f32 - 1.0) * 4.5, 25.0))
        .collect();
    s.step(20);
    let view = ([-3.5, 2.6, -8.0], [0.0, 0.3, 0.0]);
    let whole = s.shot("1_intactes", view.0, view.1);
    // Une voiture immobile ne s'enfonce pas d'une image à l'autre.
    for _ in 0..30 {
        s.shot("1_intactes", view.0, view.1);
    }
    let later = s.shot("1_intactes", view.0, view.1);
    let sunk = change(&whole, &later);
    assert!(sunk < 0.002, "voitures déplacées : {sunk}");
    for (id, blow) in ids.iter().zip([
        json!({ "side": "front", "speed_kmh": 60 }),
        json!({ "side": "front", "speed_kmh": 45, "width": 0.3 }),
        json!({ "side": "left", "speed_kmh": 40 }),
    ]) {
        let mut args = blow;
        args["id"] = id.clone();
        let out = s.json("vehicle_crash", args);
        println!("{}", out["summary"]);
    }
    s.step(3);
    s.shot("2_choc", view.0, view.1);
    s.step(60);
    let hurt = s.shot("3_cassees", view.0, view.1);
    assert!(change(&whole, &hurt) > 0.01, "{}", change(&whole, &hurt));
    for (i, name) in ["4_mur", "5_poteau", "6_flanc"].into_iter().enumerate() {
        let x = (i as f32 - 1.0) * 4.5;
        s.shot(name, [x - 2.6, 1.7, -4.6], [x - 0.4, 0.4, -0.6]);
    }
    for id in &ids {
        s.json("vehicle_repair", json!({ "id": id }));
    }
    s.step(5);
    let again = s.shot("7_reparees", view.0, view.1);
    let left = change(&whole, &again);
    assert!(left < 0.004, "reste {left}");
}

/// Une vraie course contre un mur, puis le feu du moteur.
#[test]
fn a_car_driven_into_a_wall_is_wrecked() {
    let Some(mut s) = Session::new("mur") else {
        return;
    };
    let models = cars(&s.root);
    let id = park(&mut s, &models[0], 0.0, 0.0);
    s.json(
        "create_entity",
        json!({ "components": {
            "Name": "mur",
            "Transform3d": { "translation": [0, 1, -18], "scale": [8, 2, 0.6] },
            "Model3d": { "model": "@cube" },
            "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } },
            "RigidBody3d": { "kind": "fixed" }
        } }),
    );
    s.json("vehicle_drive", json!({ "id": id, "throttle": 1 }));
    s.step(70);
    s.json("vehicle_drive", json!({ "id": id, "throttle": 0 }));
    s.step(20);
    let state = s.json("vehicle_damage", json!({ "id": id }));
    println!("{state}");
    assert!(state.to_string().contains("dent"), "{state}");
    s.shot("8_mur_conduit", [-4.5, 2.0, -17.0], [0.0, 0.5, -15.0]);
    s.json(
        "vehicle_crash",
        json!({ "id": id, "side": "front", "speed_kmh": 110 }),
    );
    s.step(60);
    s.shot("9_feu", [-7.0, 2.6, -17.0], [0.0, 1.2, -14.5]);
}

/// Une voiture assemblée à l'atelier, sans fichier de modèle, plie aussi.
#[test]
fn a_workshop_car_bends_too() {
    let Some(mut s) = Session::new("atelier") else {
        return;
    };
    s.json(
        "vehicle_design",
        json!({ "name": "maison", "text": "une berline de 1500 kg" }),
    );
    let car = s.json(
        "vehicle_spawn",
        json!({ "type": "vehicles/maison.sevehicle", "position": [0, 0, 0], "yaw": 25 }),
    );
    let id = car["id"].clone();
    s.step(20);
    let view = ([-3.0, 1.9, -5.0], [0.0, 0.4, 0.0]);
    let whole = s.shot("10_atelier", view.0, view.1);
    let out = s.json(
        "vehicle_crash",
        json!({ "id": id, "side": "front", "speed_kmh": 60 }),
    );
    println!("{out}");
    s.step(40);
    let hurt = s.shot("11_atelier_casse", view.0, view.1);
    assert!(change(&whole, &hurt) > 0.01, "{}", change(&whole, &hurt));
}

/// Le choc se joue entre deux pas du jeu : à chaque image la tôle est un peu plus enfoncée, et
/// le nez reste contre le mur. Au ralenti c'est la même chose, plus lentement.
#[test]
fn the_sheet_bends_little_by_little_between_two_ticks() {
    let Some(mut s) = Session::new("ralenti") else {
        return;
    };
    let model = "berline.glb";
    let demo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../demos/voiture-reference/assets/models")
        .join(model);
    std::fs::copy(demo, s.root.join(model)).unwrap();
    let car = s.json(
        "vehicle_spawn",
        json!({ "preset": "propulsion", "position": [0, 0, 0] }),
    );
    let id = car["id"].clone();
    s.json(
        "set_component",
        json!({ "id": id, "component": "Model3d", "value": { "model": model } }),
    );
    s.json(
        "create_entity",
        json!({ "components": {
            "Name": "mur",
            "Transform3d": { "translation": [0, 1, -5.6], "scale": [5, 2, 1.2] },
            "Model3d": { "model": "@cube" },
            "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } },
            "RigidBody3d": { "kind": "fixed" }
        } }),
    );
    s.step(20);
    let view = ([-5.4, 1.5, -4.2], [0.0, 0.6, -3.0]);
    s.shot("20_arret", view.0, view.1);
    let mut state = s.json("get_component", json!({ "id": id, "name": "VehicleState" }));
    let speed = 50.0 / 3.6;
    state["velocity"] = json!([0, 0, -speed]);
    state["speed"] = json!(speed);
    s.json(
        "set_component",
        json!({ "id": id, "component": "VehicleState", "value": state }),
    );
    let step = std::time::Duration::from_millis(10);
    let mut shots = Vec::new();
    let mut hit = None;
    for i in 0..60 {
        s.engine.advance(step);
        let read = s.json("vehicle_black_box", json!({ "id": id }));
        if hit.is_none() && read["shocks"][0].is_object() {
            hit = Some(i);
            println!("{read}");
        }
        if hit.is_none_or(|h| i < h + 25) {
            shots.push(s.shot(&format!("21_choc_{i:02}"), view.0, view.1));
        }
    }
    let hit = hit.expect("un choc");
    // Pendant l'écrasement, dix images de suite montrent dix tôles différentes.
    let moving = (hit + 1..hit + 6)
        .filter(|i| change(&shots[*i], &shots[i + 1]) > 0.001)
        .count();
    assert!(moving >= 4, "{moving} images sur 5 ont changé");
}
