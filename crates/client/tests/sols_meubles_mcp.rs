//! Phase 176 par MCP : « mets une dune », « une pelle creuse un trou », une voiture qui s'enlise dans
//! la neige, puis les images. Demande un GPU ; sans GPU : images ignorées, sauf si
//! `SE_REQUIRE_GPU=1`. `SE_SHOT_DIR=dossier` enregistre les captures.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use client::loose_view::LooseView;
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
    capturer: Option<Capturer>,
    root: PathBuf,
    size: [u32; 2],
}

impl Session {
    fn new(name: &str) -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics_components(&mut engine.registry).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_audio::register_audio_components(&mut engine.registry).unwrap();
        let root = std::env::temp_dir().join(format!("se-sols-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        se_grains::install_loose_ground(&mut engine);
        se_vehicle::install(&mut engine).unwrap();
        let mut session = Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Some(Capturer::new(root.clone(), TextureFilter::Linear)),
            root,
            size: [960, 540],
        };
        let tiny = json!({ "width": 64, "height": 64 });
        if let Err(e) = session.call("screenshot", tiny) {
            assert!(
                std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"),
                "GPU requis (SE_REQUIRE_GPU=1) : {e}"
            );
            eprintln!("rendu ignoré : {e}");
            session.capturer = None;
        }
        session
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let capturer = &mut self.capturer;
        let mut capture = |engine: &mut Engine, req: &ScreenshotRequest| match capturer {
            Some(c) => c.capture(engine, req),
            None => Err("pas de GPU".to_owned()),
        };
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
        let reply = self
            .call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"));
        reply
            .into_iter()
            .find_map(|c| match c {
                ToolContent::Json(v) => Some(v),
                ToolContent::Text(t) => serde_json::from_str(&t).ok(),
                ToolContent::Png(_) => None,
            })
            .unwrap()
    }

    /// `None` sans GPU.
    fn shot(&mut self, name: &str, eye: Value, at: Value) -> Option<ImageData> {
        self.capturer.as_ref()?;
        let args =
            json!({ "width": self.size[0], "height": self.size[1], "eye": eye, "look_at": at });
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
        Some(ImageData::from_png_bytes(&png, name).unwrap())
    }

    fn create(&mut self, components: Value) -> u64 {
        let out = self.json("create_entity", json!({ "components": components }));
        out["id"].as_u64().unwrap()
    }

    fn step(&mut self, ticks: u32) {
        self.call("step", json!({ "n": ticks })).unwrap();
    }

    fn floor_and_sun(&mut self) {
        self.create(json!({ "Name": "Dalle",
            "Transform3d": { "translation": [0.0, -0.5, 0.0], "scale": [80.0, 1.0, 80.0] },
            "Model3d": { "model": "@cube", "tint": [0.32, 0.31, 0.3, 1.0] } }));
        self.create(json!({ "Name": "Dalle solide",
            "Transform3d": { "translation": [0.0, -0.5, 0.0] },
            "Collider3d": { "shape": { "box": { "half_extents": [40.0, 0.5, 40.0] } } } }));
        self.create(json!({ "Name": "Soleil",
            "DirectionalLight": { "direction": [-0.8, -0.45, -0.35], "intensity": 3.2 } }));
    }
}

#[test]
fn a_dune_and_a_shovel_hole_are_made_by_mcp() {
    let mut s = Session::new("dune");
    s.floor_and_sun();
    let ground = s.json(
        "loose_ground",
        json!({ "size": [16, 16], "depth": 0.5, "soil": "sand" }),
    );
    let id = ground["id"].as_u64().unwrap();
    s.step(2);
    let before = s.json("loose_state", json!({ "id": id }));
    // « Mets une dune ».
    s.json(
        "loose_shape",
        json!({ "shape": "dune", "position": [-2, 0.5, -2] }),
    );
    // « Une pelle creuse un trou ».
    let hole = json!({ "shape": "hole", "position": [3, 0.5, 3] });
    s.json("loose_shape", hole.clone());
    let made = s.json("loose_state", json!({ "id": id }));
    s.step(100);
    let points = json!([[-2, 0, -2], [3, 0, 3], [7, 0, -7]]);
    let after = s.json("loose_state", json!({ "id": id, "points": points }));
    println!("{after:#}");
    let height = |i: usize| after["points"][i]["height"].as_f64().unwrap();
    assert!((1.4..1.75).contains(&height(0)), "dune : {}", height(0));
    assert!((0.05..0.35).contains(&height(1)), "trou : {}", height(1));
    let mass = |v: &Value| v["grounds"][0]["mass_kg"].as_f64().unwrap();
    assert!(mass(&made) > mass(&before) * 1.05);
    assert_eq!(
        mass(&made),
        mass(&after),
        "le sable s'éboule sans rien perdre"
    );
    s.shot("dune", json!([6.5, 3.2, 8.5]), json!([-0.5, 0.4, -0.5]));
    s.shot("trou", json!([5.2, 1.9, 5.0]), json!([3.3, 0.3, 2.9]));

    // Tout s'annule, et une demande impossible dit pourquoi.
    s.call("undo", json!({})).unwrap();
    s.call("undo", json!({})).unwrap();
    let undone = s.json("loose_state", json!({ "id": id }));
    assert_eq!(mass(&undone), mass(&before));
    let mut far = hole;
    far["position"] = json!([30, 0, 30]);
    let error = s.call("loose_shape", far).unwrap_err();
    assert!(error.contains("loose_ground"), "{error}");
    let error = s
        .call(
            "loose_ground",
            json!({ "size": [2000, 2000], "cell": 0.05 }),
        )
        .unwrap_err();
    assert!(error.contains("cell"), "{error}");
}

#[test]
fn poured_sand_rests_at_its_angle_and_keeps_its_mass_for_a_minute() {
    let mut s = Session::new("tas");
    s.floor_and_sun();
    let ground = s.json(
        "loose_ground",
        json!({ "size": [12, 12], "depth": 0.1, "soil": "sand" }),
    );
    let id = ground["id"].as_u64().unwrap();
    for _ in 0..8 {
        let heap = json!({ "shape": "heap", "position": [0, 0.1, 0], "liters": 250 });
        s.json("loose_shape", heap);
        s.step(4);
    }
    let mass = |v: &Value| v["grounds"][0]["mass_kg"].as_f64().unwrap();
    let poured = s.json("loose_state", json!({ "id": id }));
    s.step(60 * 20);
    let (mut angles, near, far) = (Vec::new(), 0.4, 1.0);
    let mut last = Value::Null;
    for k in 0..8 {
        let (sin, cos) = (f64::from(k) * std::f64::consts::FRAC_PI_4).sin_cos();
        let points = json!([[near * cos, 0, near * sin], [far * cos, 0, far * sin]]);
        last = s.json("loose_state", json!({ "id": id, "points": points }));
        let height = |i: usize| last["points"][i]["height"].as_f64().unwrap();
        angles.push(((height(0) - height(1)) / (far - near)).atan().to_degrees());
    }
    let mean = angles.iter().sum::<f64>() / 8.0;
    println!("talus {mean:.2}° : {angles:.1?}");
    assert!((mean - 34.0).abs() < 2.0, "talus à {mean}° : {angles:?}");
    let drift = (mass(&last) / mass(&poured) - 1.0).abs();
    assert!(drift < 1e-3, "masse changée de {drift}");
    s.shot("tas", json!([3.2, 1.8, 3.6]), json!([0, 0.4, 0]));
}

#[test]
fn a_car_made_by_mcp_gets_stuck_in_deep_snow() {
    let mut s = Session::new("neige");
    s.floor_and_sun();
    s.json(
        "loose_ground",
        json!({ "position": [0, 0, -18], "size": [14, 36], "depth": 0.45, "soil": "neige" }),
    );
    let spawn = json!({ "preset": "propulsion", "position": [0, 0, 5], "yaw": 0 });
    let car = s.json("vehicle_spawn", spawn)["id"].as_u64().unwrap();
    s.json("vehicle_drive", json!({ "id": car, "throttle": 1 }));
    s.step(200);
    let at = |s: &mut Session| {
        let e = s.json("vehicle_status", json!({ "id": car }));
        e["position"][2].as_f64().unwrap()
    };
    let first = at(&mut s);
    s.step(60);
    let last = at(&mut s);
    println!("de z = {first:.2} m à {last:.2} m");
    assert!((-28.0..-1.0).contains(&last) && (last - first).abs() < 0.5);
    let state = s.json("loose_state", json!({}));
    assert!(state["grounds"][0]["deepest_print"].as_f64().unwrap() > 0.15);
    s.shot("neige", json!([5.5, 2.6, 2.5]), json!([0.0, 0.2, -4.5]));
}

/// Roue et objet qui remuent le sol : des grains prennent la place de la surface, puis s'effacent.
#[test]
fn grains_dress_what_stirs_the_ground() {
    let mut s = Session::new("grains");
    s.floor_and_sun();
    for (soil, x, depth) in [("sand", -4.0, 0.3), ("neige", 4.0, 0.35)] {
        s.json(
            "loose_ground",
            json!({ "position": [x, 0, 0], "size": [6, 14], "depth": depth, "soil": soil }),
        );
    }
    s.step(2);
    // Peu de petites images suffisent pour compter ; un film se regarde.
    let seen = std::env::var("SE_SHOT_DIR").is_ok();
    let (size, ticks, fields) = if seen {
        ([640, 360], 40, 2)
    } else {
        ([64, 36], 12, 1)
    };
    s.size = size;
    for (name, x) in [("sable", -4.0), ("neige", 4.0)].into_iter().take(fields) {
        s.create(json!({ "Name": "Boulet",
            "Transform3d": { "translation": [x - 0.8, 1.4, 1.0], "scale": [0.5, 0.5, 0.5] },
            "Model3d": { "model": "@sphere", "tint": [0.25, 0.27, 0.3, 1.0] },
            "RigidBody3d": { "kind": "dynamic", "velocity": [2.5, -2.0, 0.0] },
            "Collider3d": { "shape": { "sphere": { "radius": 0.25 } }, "density": 2700.0 } }));
        let mass = |s: &mut Session| {
            let state = s.json("loose_state", json!({}));
            let grounds = state["grounds"].as_array().unwrap();
            grounds
                .iter()
                .map(|g| g["mass_kg"].as_f64().unwrap())
                .sum::<f64>()
        };
        let before = mass(&mut s);
        let mut most = 0;
        for i in 0..ticks {
            s.step(1);
            if s.capturer.is_none() {
                continue;
            }
            let eye = json!([x + 0.75, 0.75, 1.75]);
            let file = format!("grains-{name}-{i:02}");
            s.shot(&file, eye, json!([x + 0.05, 0.3, 1.0]));
            most = most.max(grains(&s));
        }
        println!(
            "{name} : {most} grains au plus fort, {} à la fin",
            grains(&s)
        );
        assert!(s.capturer.is_none() || (5_000..200_000).contains(&most));
        assert_eq!(before, mass(&mut s), "{name} : aucune perte");
    }
}

fn grains(s: &Session) -> u32 {
    let view = s.engine.world.get_non_send::<LooseView>();
    view.map_or(0, LooseView::grains)
}
