//! Phase 28 pilotée par l'IA : ville procédurale, végétation, navmesh, obstacle dynamique et
//! foule de 500 PNJ, uniquement par les outils MCP ; capture d'écran de la ville peuplée.
//!
//! Rendu GPU réel (matériel ou logiciel) pour la capture : sans GPU, la capture est sautée,
//! sauf si `SE_REQUIRE_GPU=1`. `SE_SHOT_DIR=dossier` enregistre les captures.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::TextureFilter;
use serde_json::{Value, json};

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
    assets: PathBuf,
}

impl Session {
    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let assets = self.assets.clone();
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, req: &ScreenshotRequest| capturer.capture(engine, req);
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
        rx.blocking_recv().unwrap()
    }

    /// Appel qui doit réussir ; renvoie le premier bloc JSON.
    fn ok(&mut self, tool: &str, args: Value) -> Value {
        let reply = self
            .call(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"));
        for c in &reply {
            if let ToolContent::Text(t) = c {
                if let Ok(v) = serde_json::from_str::<Value>(t) {
                    return v;
                }
                println!("{tool} → {t}");
            }
        }
        Value::Null
    }

    fn screenshot(&mut self, name: &str, eye: [f32; 3], look_at: [f32; 3]) -> Option<Vec<u8>> {
        let reply = match self.call(
            "screenshot",
            json!({"width": 1280, "height": 720, "eye": eye, "look_at": look_at}),
        ) {
            Ok(reply) => reply,
            Err(err) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("capture ignorée (pas de GPU) : {err}");
                return None;
            }
            Err(err) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {err}"),
        };
        let png = reply.into_iter().find_map(|c| match c {
            ToolContent::Png(bytes) => Some(bytes),
            _ => None,
        })?;
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), &png).unwrap();
        }
        Some(png)
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn ai_builds_a_city_and_fills_it_with_500_npcs() {
    let assets = std::env::temp_dir().join(format!("se_phase28_{}", std::process::id()));
    std::fs::create_dir_all(&assets).unwrap();
    let mut s = Session {
        engine: Engine::new(20.0).unwrap(),
        history: CommandHistory::default(),
        run: RunState { paused: true },
        log: McpLog::default(),
        capturer: Capturer::new(assets.clone(), TextureFilter::Linear),
        assets: assets.clone(),
    };
    // Les outils sont listés et classés.
    let names: Vec<&str> = se_mcp::tool_defs().iter().map(|t| t.name).collect();
    for t in [
        "city_generate",
        "vegetation_scatter",
        "vegetation_brush",
        "nav_build",
        "nav_path",
        "nav_add_obstacle",
        "crowd_spawn",
        "crowd_status",
    ] {
        assert!(names.contains(&t), "{t}");
    }

    // 1. Ville de 600 m : kit et modèles écrits, entités créées.
    let city = s.ok(
        "city_generate",
        json!({"params": {"seed": 28, "size": [600, 600]}}),
    );
    println!("ville : {city}");
    assert!(city["buildings"].as_u64().unwrap() > 300);
    assert!(assets.join("models/kit/ville_simple.sekit").exists());
    assert!(assets.join("models/kit/pnj.glb").exists());
    // Régénérer sans confirmation est refusé (remplacement).
    let err = s.call("city_generate", json!({})).unwrap_err();
    assert!(err.contains("confirm"), "{err}");

    // 2. Végétation : pinceau dans un coin, puis retrait partiel.
    let added = s.ok(
        "vegetation_brush",
        json!({"mode": "add", "center": [-330, -330], "radius": 25, "density": 6}),
    );
    assert!(added["added"].as_u64().unwrap() > 10, "{added}");
    let err = s
        .call(
            "vegetation_brush",
            json!({"mode": "remove", "center": [-330, -330], "radius": 8}),
        )
        .unwrap_err();
    assert!(err.contains("confirm"), "{err}");
    s.ok(
        "vegetation_brush",
        json!({"mode": "remove", "center": [-330, -330], "radius": 8, "confirm": true}),
    );
    let scattered = s.ok(
        "vegetation_scatter",
        json!({"min": [-360, 310], "max": [360, 360], "density": 0.8, "seed": 5}),
    );
    assert!(scattered["created"].as_u64().unwrap() > 100, "{scattered}");

    // 3. Navmesh automatique (emprise de la ville).
    let nav = s.ok("nav_build", json!({}));
    println!("navmesh : {nav}");
    assert!(nav["stats"]["regions"].as_u64().unwrap() > 1000);
    let path = s.ok("nav_path", json!({"from": [-290, -290], "to": [290, 290]}));
    let len = path["length"].as_f64().unwrap();
    assert!(len > 800.0 && len < 1400.0, "{path}");
    let err = s
        .call("nav_path", json!({"from": [0, 0], "to": [5000, 0]}))
        .unwrap_err();
    assert!(err.contains("hors"), "{err}");

    // 4. Foule : 500 PNJ (moitié A*, moitié flow fields vers les lieux remarquables).
    let crowd = s.ok("crowd_spawn", json!({"count": 500, "seed": 7}));
    assert_eq!(crowd["created"], 500);
    s.ok("step", json!({"n": 400}));

    // 5. Obstacle dynamique en travers d'une rue : réparation locale du navmesh.
    let start = path["points"][0].clone();
    let obstacle = s.ok(
        "nav_add_obstacle",
        json!({"position": [start[0], start[2]], "half_extents": [3, 3], "name": "chantier"}),
    );
    assert!(
        obstacle["tiles_rebuilt"].as_u64().unwrap() >= 1,
        "{obstacle}"
    );
    // Le départ, maintenant dans l'obstacle, est recalé hors de lui (≥ 3 m + rayon).
    let around = s.ok(
        "nav_path",
        json!({"from": [start[0], start[2]], "to": [290, 290]}),
    );
    let p0 = &around["points"][0];
    let dx = (p0[0].as_f64().unwrap() - start[0].as_f64().unwrap()).abs();
    let dz = (p0[2].as_f64().unwrap() - start[2].as_f64().unwrap()).abs();
    assert!(dx.max(dz) >= 3.0, "{p0} / {start}");
    s.ok("step", json!({"n": 200}));
    let status = s.ok("crowd_status", json!({}));
    println!("foule : {status}");
    assert_eq!(status["agents"], 500);
    assert!(
        status["crowd"]["arrivals"].as_u64().unwrap() >= 100,
        "{status}"
    );
    assert!(
        status["max_stuck_ticks"].as_u64().unwrap() < 200,
        "{status}"
    );
    // Undo de l'obstacle : le chemin redevient possible.
    s.ok("undo", json!({}));
    s.ok("step", json!({"n": 1}));
    s.ok(
        "nav_path",
        json!({"from": [start[0], start[2]], "to": [290, 290]}),
    );

    // 6. Captures : vue d'ensemble et rue animée.
    s.screenshot("phase28_ville", [-120.0, 260.0, 380.0], [20.0, 0.0, 20.0]);
    let busy = s.ok("query_entities", json!({"with": ["Landmark"]}));
    let landmark = busy
        .as_array()
        .or_else(|| busy["entities"].as_array())
        .and_then(|a| a.first().cloned());
    let target = landmark
        .and_then(|l| l["id"].as_u64())
        .and_then(|id| {
            s.ok("get_component", json!({"id": id, "name": "Transform3d"}))["translation"]
                .as_array()
                .cloned()
        })
        .map_or([0.0, 0.0, 0.0], |t| {
            [
                t[0].as_f64().unwrap() as f32,
                0.0,
                t[2].as_f64().unwrap() as f32,
            ]
        });
    s.screenshot(
        "phase28_rue",
        [target[0] + 22.0, 16.0, target[2] + 30.0],
        target,
    );
    let _ = std::fs::remove_dir_all(&assets);
}
