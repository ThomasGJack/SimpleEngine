//! Validation phase 194, uniquement par MCP : pluie, flaques, gerbes, séchage et adhérence.
//! Rendu GPU réel ; sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
//! `SE_SHOT_DIR=dossier` enregistre les captures.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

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
    fn new() -> Self {
        // Modèles et vidéo s'écrivent dans un dossier d'essai.
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("se-pluie-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut s = Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Linear),
            root,
        };
        s.ok(
            "create_entity",
            json!({"components": {
                "Name": "sol",
                "Model3d": {"model": "@plan"},
                "Material3d": {"base_color": [0.1, 0.1, 0.1, 1.0], "roughness": 0.9},
                "Transform3d": {"translation": [0, 0, 0], "scale": [3000, 1, 3000]}
            }}),
        );
        for (i, x) in [-6.0, 0.0, 6.0].into_iter().enumerate() {
            s.ok(
                "create_entity",
                json!({"components": {
                    "Name": format!("maison {i}"),
                    "Model3d": {"model": "@cube", "tint": [0.6, 0.35, 0.25, 1.0]},
                    "Transform3d": {"translation": [x, 1.5, -14], "scale": [3, 3, 3]}
                }}),
            );
        }
        // Même préréglage sur toutes les machines.
        s.ok("set_render_quality", json!({"quality": "high"}));
        s
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let assets = self.root.clone();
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

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        let reply = self
            .call(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"));
        reply
            .iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => serde_json::from_str(t).ok(),
                _ => None,
            })
            .unwrap_or(Value::Null)
    }

    /// Capture depuis `eye` vers `look` ; `None` sans GPU.
    fn shot(&mut self, name: &str, eye: [f32; 3], look: [f32; 3]) -> Option<ImageData> {
        let args = json!({
            "width": 640, "height": 360, "eye": eye, "look_at": look
        });
        let reply = match self.call("screenshot", args) {
            Ok(reply) => reply,
            Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("test GPU ignoré : {e}");
                return None;
            }
            Err(e) => panic!("{name} : {e}"),
        };
        let png = reply
            .iter()
            .find_map(|c| match c {
                ToolContent::Png(bytes) => Some(bytes.clone()),
                _ => None,
            })
            .unwrap();
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), &png).unwrap();
        }
        Some(ImageData::from_png_bytes(&png, name).unwrap())
    }

    /// Laisse passer `seconds` de jeu.
    fn wait(&mut self, seconds: f32) {
        self.engine.run_ticks((seconds * 20.0).round() as u64);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Part des pixels du sol (bas de l'image) bien plus clairs que le sol ordinaire : l'eau y
/// renvoie le ciel.
fn mirrors(image: &ImageData) -> f32 {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let mut lights: Vec<f32> = (image
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .skip(w * (h * 57 / 100)))
    .map(|p| f32::from(p[0]) + f32::from(p[1]) + f32::from(p[2]))
    .collect();
    lights.sort_unstable_by(f32::total_cmp);
    let usual = lights[lights.len() / 4].max(1.0);
    let bright = lights.iter().filter(|l| **l > 1.4 * usual).count();
    bright as f32 / lights.len() as f32
}

/// « Fais tomber 10 mm/h pendant dix minutes sur cette route puis laisse sécher » : le tableau,
/// l'adhérence et le bilan d'eau, puis la scène elle-même qui se mouille et sèche.
#[test]
fn ten_minutes_of_rain_on_a_road_are_measured() {
    let mut s = Session::new();
    s.ok("set_time_of_day", json!({"hour": 13, "day_length": 0}));
    s.ok("set_wind", json!({"x": 3, "z": 0}));
    let trial = s.ok(
        "rain_trial",
        json!({"x": 5, "z": 30, "mm_h": 10, "minutes": 10, "dry_minutes": 90}),
    );
    let table = trial["table"].as_array().unwrap();
    let of = |row: &Value, key: &str| row[key].as_f64().unwrap();
    let (first, last) = (&table[0], &table[table.len() - 1]);
    let soaked = (table.iter())
        .min_by(|a, b| of(a, "grip").total_cmp(&of(b, "grip")))
        .unwrap();
    println!("sec {first}\ntrempé {soaked}\nfin {last}");
    assert!(table.len() > 20);
    assert!(of(soaked, "grip") < 0.85 * of(first, "grip"));
    assert!(of(soaked, "stop_m") > 1.15 * of(first, "stop_m"));
    assert!(of(last, "grip") > of(soaked, "grip"));
    assert!(of(&trial, "balance_gap") < 0.01, "{trial}");
    let dry_after = of(&trial, "dry_after_minutes");
    assert!((15.0..120.0).contains(&dry_after), "{dry_after} min");

    // La même pluie pour de vrai, une heure de ciel par minute de jeu.
    let plan = s.ok(
        "make_it_rain",
        json!({"mm_h": 10, "minutes": 10, "x": 5, "z": 30, "wait": 60}),
    );
    assert!((of(&plan, "total_mm") - 1.67).abs() < 0.3, "{plan}");
    assert!(of(&plan, "wind_rises") < of(&plan, "rain_starts"), "{plan}");
    assert!(
        of(&plan, "first_thunder") < of(&plan, "rain_ends"),
        "{plan}"
    );
    s.ok("set_sky", json!({"speed": 60}));
    let water = |s: &mut Session| {
        let sky = s.ok("get_sky", json!({"x": 5, "z": 30}));
        let here = &sky["here"];
        (of(here, "rain"), of(here, "ground_water_mm"))
    };
    let start = of(&plan, "rain_starts") as f32;
    let end = of(&plan, "rain_ends") as f32;
    s.wait(0.5 * (start + end) / 60.0);
    let (rain, _) = water(&mut s);
    assert!(rain > 3.0, "{rain} mm/h au milieu de l'averse");
    s.wait((0.5 * (end - start) + 60.0) / 60.0);
    let (rain, film) = water(&mut s);
    assert!(rain < 0.5 && film > 0.2, "{rain} mm/h, {film} mm");
    let dry = of(&plan, "road_dry") as f32;
    s.wait((dry - end) / 60.0 + 2.0);
    let (_, film) = water(&mut s);
    assert!(film < 0.03, "{film} mm une fois sec");
}

/// Ce qui se voit : un sol sec, la courte vidéo de l'averse qui arrive, les flaques, une voiture
/// qui lève l'eau.
#[test]
fn rain_puddles_and_spray_are_shown() {
    let mut s = Session::new();
    s.ok("set_time_of_day", json!({"hour": 15, "day_length": 0}));
    s.ok(
        "set_sky",
        json!({"stratus": 1, "cumulus": 0, "cirrus": 0, "rain": 0, "speed": 60}),
    );
    let road = ([0.0, 1.7, 6.0], [0.0, 1.0, -14.0]);
    let Some(dry) = s.shot("sec", road.0, road.1) else {
        return;
    };
    s.ok("set_sky", json!({"rain": 20}));
    s.wait(10.0);
    s.ok("set_sky", json!({"speed": 1}));
    let wet = s.shot("averse", road.0, road.1).unwrap();
    let (before, after) = (mirrors(&dry), mirrors(&wet));
    println!("reflets : {before} puis {after}");
    assert!(before < 0.01 && after > 0.02, "{before} puis {after}");
    let car = s.ok(
        "vehicle_spawn",
        json!({"preset": "berline", "position": [0, 0, 80], "yaw": 0}),
    )["id"]
        .clone();
    s.ok("vehicle_drive", json!({"id": car, "throttle": 1}));
    s.wait(5.0);
    let at = s.ok("vehicle_status", json!({"id": car}));
    let z = at["position"][2].as_f64().unwrap() as f32;
    s.shot("gerbe-arriere", [2.5, 1.5, z + 12.0], [0.0, 0.6, z]);
    let film = s
        .call(
            "record_video",
            json!({"target": car, "ticks": 20, "frames": 4, "width": 320, "height": 180}),
        )
        .unwrap();
    assert!(film.iter().any(|c| matches!(c, ToolContent::Png(_))));
    assert!(s.root.join("captures/video.gif").is_file());
}
