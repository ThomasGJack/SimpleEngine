//! Phase 160 à l'écran, entièrement par MCP : un immeuble de 5 étages perd deux poteaux et la
//! partie qu'ils portaient, une poutre de béton armé montre ses aciers, un poteau d'acier plie,
//! le bois part en échardes. Demande un GPU ; sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
//! `SE_SHOT_DIR=dossier` enregistre les captures.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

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
    /// Un moteur sans image, avec un sol.
    fn open(name: &str) -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics_components(&mut engine.registry).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_audio::register_audio_components(&mut engine.registry).unwrap();
        se_destruction::register_destruction_components(&mut engine.registry).unwrap();
        se_liquid::install_liquids(&mut engine);
        se_heat::install_heat(&mut engine);
        se_gas::install_gas(&mut engine);
        se_destruction::install_physics_with_destruction(
            &mut engine,
            se_physics::Physics3dConfig::default(),
        );
        let root =
            std::env::temp_dir().join(format!("se-effondrement160-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mut s = Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Nearest),
            root,
        };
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
        s
    }

    /// Le même, qui sait prendre des captures ; `None` sans GPU.
    fn new(name: &str) -> Option<Self> {
        let mut s = Self::open(name);
        if let Err(e) = s.call("screenshot", json!({ "width": 64, "height": 64 })) {
            assert!(
                std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"),
                "GPU requis (SE_REQUIRE_GPU=1) : {e}"
            );
            eprintln!("rendu ignoré : {e}");
            return None;
        }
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

fn part(made: &Value, name: &str) -> Value {
    let parts = made["parts"].as_array().unwrap();
    let found = parts
        .iter()
        .find(|p| p["name"].as_str().unwrap().ends_with(name));
    found.unwrap_or_else(|| panic!("« {name} » absent"))["id"].clone()
}

#[test]
fn a_building_loses_two_posts_and_what_they_carried() {
    let Some(mut s) = Session::new("immeuble") else {
        return;
    };
    let made = s.json(
        "structure_object",
        json!({ "kind": "building", "position": [0, 0, 0] }),
    );
    s.step(40);
    let (eye, at) = ([-19.0, 9.0, 17.0], [-2.0, 6.0, 0.0]);
    let whole = s.shot("immeuble-1-entier", eye, at);
    let state = s.json("structure_state", json!({}));
    assert_eq!(state["fallen"], json!([]), "il tombe tout seul");
    for name in ["poteau A1 étage 0", "poteau A2 étage 0"] {
        let id = part(&made, name);
        s.json("delete_entity", json!({ "id": id, "confirm": true }));
    }
    s.step(24);
    s.shot("immeuble-2-chute", eye, at);
    s.step(150);
    let ruin = s.shot("immeuble-3-ruine", eye, at);
    s.shot("immeuble-4-debris", [-13.0, 2.2, 9.0], [-5.0, 1.0, 0.0]);
    let moved = change(&whole, &ruin);
    assert!(moved > 0.03, "l'image change peu : {moved}");
    let state = s.json("structure_state", json!({}));
    let fallen = state["fallen"].as_array().unwrap().len();
    println!("{}", state["totals"]);
    assert!(state["totals"]["parts"].as_u64().unwrap() > 100, "{fallen}");

    let cleared = s.json("debris_clear", json!({}));
    assert!(cleared["removed"].as_u64().unwrap() > 20, "{cleared}");
    s.step(2);
    s.shot("immeuble-5-deblaye", eye, at);
}

#[test]
fn each_material_breaks_its_own_way() {
    let Some(mut s) = Session::new("matieres") else {
        return;
    };
    let mut made = Vec::new();
    for (i, (material, size)) in [
        ("concrete", [0.3, 2.6, 0.3]),
        ("pine", [0.2, 2.6, 0.2]),
        ("brick", [1.2, 2.2, 0.22]),
        ("steel", [0.12, 2.6, 0.12]),
    ]
    .into_iter()
    .enumerate()
    {
        let x = -3.0 + 2.0 * i as f32;
        let kind = if material == "brick" { "wall" } else { "post" };
        let post = s.json(
            "structure_object",
            json!({ "kind": kind, "position": [x, 0, 0], "size": size, "material": material }),
        );
        made.push((post["id"].clone(), x));
    }
    let (eye, at) = ([0.0, 1.9, 6.5], [0.0, 1.0, 0.0]);
    s.step(5);
    let before = s.shot("matieres-1", eye, at);
    for (id, x) in &made {
        // Une voiture à 20 km/h fissure un poteau armé ; il faut un choc de ville pour le rompre.
        let speed = if *x == -3.0 { 14 } else { 6 };
        s.json(
            "destruction_hit",
            json!({ "id": id, "point": [x, 1.2, 0], "direction": [0, 0, -1],
                    "mass": 1200, "speed": speed }),
        );
    }
    s.step(60);
    let after = s.shot("matieres-2", eye, at);
    s.shot("matieres-3-aciers", [-3.0, 1.2, 2.2], [-3.0, 0.7, -0.4]);
    s.shot("matieres-4-metal", [6.5, 1.4, 0.6], [3.0, 1.1, -0.3]);
    assert!(change(&before, &after) > 0.01);
    let state = s.json("structure_state", json!({}));
    println!("{}", state["breaks"]);
    let causes: Vec<&str> = state["breaks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["cause"].as_str().unwrap())
        .collect();
    assert!(causes.contains(&"bent"), "l'acier ne plie pas : {causes:?}");
}

/// Le critère par MCP : une poutre posée sur deux poteaux tient à 90 % de la charge de la
/// formule (`q·L = 8·f·W/L`, moins son propre poids) et casse à 110 %.
#[test]
fn a_loaded_beam_breaks_at_the_formula_through_mcp() {
    let library = se_matter::Library::builtin().unwrap();
    for material in ["pine", "concrete"] {
        let law = se_destruction::structure::law::Law::of(library, material).unwrap();
        let span = 4.96;
        let known =
            8.0 * law.bending * (0.2_f64.powi(3) / 6.0) / span / 9.81 - law.density * 5.0 * 0.04;
        for (share, breaks) in [(0.9, false), (1.1, true)] {
            let mut s = Session::open(&format!("poutre-{material}-{breaks}"));
            for x in [-2.48, 2.48] {
                s.json(
                    "structure_object",
                    json!({ "kind": "post", "material": "steel", "size": [0.04, 2, 0.4],
                            "position": [x, 0, 0] }),
                );
            }
            let beam = s.json(
                "structure_object",
                json!({ "kind": "beam", "material": material, "size": [5, 0.2, 0.2],
                        "position": [0, 2, 0], "resting": true, "rebar": 0,
                        "load": known * share }),
            );
            s.step(10);
            let state = s.json("structure_state", json!({ "id": beam["id"] }));
            let broken = !state["breaks"].as_array().unwrap().is_empty();
            assert_eq!(broken, breaks, "{material} à {share} : {state}");
        }
    }
}

/// Par MCP toujours : une explosion couche un mur, un poteau d'acier chauffé à 1000 °C lâche sa
/// dalle, et le même poteau froid la tient.
#[test]
fn blasts_and_heat_bring_structures_down_through_mcp() {
    let mut s = Session::open("feu-et-souffle");
    let wall = s.json(
        "structure_object",
        json!({ "kind": "wall", "material": "brick", "position": [30, 0, 0] }),
    );
    let mut slabs = Vec::new();
    for x in [-10.0, 0.0] {
        let post = s.json(
            "structure_object",
            json!({ "kind": "post", "material": "steel", "size": [0.04, 2.8, 0.04],
                    "position": [x, 0, 0] }),
        );
        let slab = s.json(
            "structure_object",
            json!({ "kind": "slab", "material": "concrete", "size": [2, 0.2, 2],
                    "position": [x, 2.8, 0] }),
        );
        slabs.push((post["id"].clone(), slab["id"].clone()));
    }
    s.step(20);
    let state = s.json("structure_state", json!({}));
    assert_eq!(state["fallen"], json!([]), "{state}");
    s.json("heat_object", json!({ "id": slabs[1].0, "celsius": 1000 }));
    s.json("gas_blast", json!({ "position": [30, 1, 5], "tnt": 20 }));
    // L'acier met une minute à chauffer à cœur.
    s.step(1200);
    let heat = s.json("heat_state", json!({ "id": slabs[1].0 }));
    let down = |s: &mut Session, id: &Value| {
        let state = s.json("structure_state", json!({}));
        let list = |k: &str| state[k].as_array().cloned().unwrap_or_default();
        list("fallen").contains(id) || list("breaks").iter().any(|b| b["id"] == *id)
    };
    assert!(down(&mut s, &wall["id"]), "le mur tient");
    assert!(!down(&mut s, &slabs[0].1), "le poteau froid lâche");
    assert!(down(&mut s, &slabs[1].1), "le poteau chaud tient : {heat}");
}
