//! Validation phase 82 (Semis) : depuis un seul texte, l'IA génère par MCP une île avec
//! forêt, labyrinthe et donjon sous la montagne, la vérifie par captures (vue aérienne,
//! labyrinthe, intérieur du donjon) et la même graine redonne le même monde dans un moteur
//! neuf.
//!
//! Rendu GPU réel (matériel ou logiciel) : sans GPU, les captures sont sautées, sauf si
//! `SE_REQUIRE_GPU=1`. `SE_SHOT_DIR=dossier` enregistre les captures et l'aperçu.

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

const TEXT: &str = "Île avec forêt, un labyrinthe et un donjon sous la montagne";

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
    assets: PathBuf,
}

impl Session {
    fn new(tag: &str) -> Self {
        let assets = std::env::temp_dir().join(format!("se_semis82_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(&assets).unwrap();
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(assets.clone(), TextureFilter::Linear),
            assets,
        }
    }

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

    fn ok(&mut self, tool: &str, args: Value) -> (Value, Option<Vec<u8>>) {
        let reply = self
            .call(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"));
        let mut v = Value::Null;
        let mut png = None;
        for c in reply {
            match c {
                ToolContent::Text(t) if v.is_null() => {
                    v = serde_json::from_str(&t).unwrap_or(Value::Null)
                }
                ToolContent::Png(p) => png = Some(p),
                _ => {}
            }
        }
        (v, png)
    }

    fn screenshot(&mut self, name: &str, eye: &Value, look_at: &Value) -> Option<Vec<u8>> {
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
        save(name, &png);
        Some(png)
    }
}

fn save(name: &str, png: &[u8]) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), png).unwrap();
    }
}

/// Part des pixels d'une capture qui ne sont pas du ciel uni (le monde est bien visible).
fn non_uniform_ratio(png: &[u8]) -> f32 {
    let img = image::load_from_memory(png).unwrap().to_rgba8();
    let corner = *img.get_pixel(img.width() / 2, 2);
    let differs = img
        .pixels()
        .filter(|p| {
            p.0.iter()
                .zip(corner.0)
                .map(|(a, b)| a.abs_diff(b) as u32)
                .sum::<u32>()
                > 30
        })
        .count();
    differs as f32 / (img.width() * img.height()) as f32
}

#[test]
fn ai_generates_an_island_from_one_sentence_and_checks_it_by_screenshot() {
    let mut s = Session::new("a");
    let (v, preview) = s.ok(
        "proc_graph_run",
        json!({"zone": "ile", "text": TEXT, "seed": 82}),
    );
    println!("compris : {}", v["understood"]);
    for r in v["reports"].as_array().unwrap() {
        println!("{} : {}", r["id"], r["summary"]);
    }
    println!("empreinte {} en {} ms", v["fingerprint"], v["elapsed_ms"]);
    save("semis_apercu_mcp", &preview.unwrap());
    let fp = v["fingerprint"].as_str().unwrap().to_owned();
    let ops: Vec<&str> = v["graph"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["op"].as_str().unwrap())
        .collect();
    for op in ["terrain", "forest", "maze", "dungeon"] {
        assert!(ops.contains(&op), "{op} dans {ops:?}");
    }
    assert_eq!(
        v["reports"][1]["details"]["solvable"], true,
        "donjon soluble"
    );

    // L'IA vérifie par capture chaque point de vue suggéré.
    let views = v["suggested_screenshots"].as_array().unwrap().clone();
    assert_eq!(views.len(), 3);
    for view in &views {
        let name = view["name"].as_str().unwrap();
        let file = if name.contains("donjon") {
            "semis_donjon"
        } else if name.contains("labyrinthe") {
            "semis_labyrinthe"
        } else {
            "semis_vue_aerienne"
        };
        if let Some(png) = s.screenshot(file, &view["eye"], &view["look_at"]) {
            let r = non_uniform_ratio(&png);
            println!(
                "{} : {:.0} % de l'image montre le monde",
                view["name"],
                r * 100.0
            );
            assert!(r > 0.3, "{} : capture presque vide ({r})", view["name"]);
        }
    }

    // Même graine dans un moteur neuf → même monde.
    let mut b = Session::new("b");
    let (vb, _) = b.ok(
        "proc_graph_run",
        json!({"zone": "ile", "text": TEXT, "seed": 82}),
    );
    assert_eq!(vb["fingerprint"].as_str().unwrap(), fp);
    assert_eq!(vb["markers"], v["markers"]);
}
