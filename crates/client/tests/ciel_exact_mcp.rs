//! Validation phase 211, uniquement par MCP : « le ciel de Lyon le 24 décembre 2026 à 22 h »
//! donne la capture et la liste des astres, chacun à sa place sur l'image ; un monde inventé a
//! deux lunes. Rendu GPU réel ; sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
//! `SE_SHOT_DIR=dossier` enregistre les captures.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use glam::Vec3;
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
    camera: Value,
}

const EYE: Vec3 = Vec3::new(0.0, 2.0, 0.0);

impl Session {
    /// Scène vide sous un ciel de ces nuages (cumulus, stratus, cirrus).
    fn new(clouds: [f32; 3]) -> Self {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut s = Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Linear),
            root,
            camera: Value::Null,
        };
        s.camera = s.ok(
            "create_entity",
            json!({"components": {
                "Camera3d": {}, "Transform3d": {"translation": EYE.to_array()}
            }}),
        )["id"]
            .clone();
        s.ok(
            "create_entity",
            json!({"components": {
                "Name": "sol",
                "Model3d": {"model": "@plan"},
                "Material3d": {"base_color": [0.1, 0.12, 0.08, 1.0], "roughness": 0.9},
                "Transform3d": {"translation": [0, 0, 0], "scale": [3000, 1, 3000]}
            }}),
        );
        s.ok("set_render_quality", json!({"quality": "high"}));
        let [cumulus, stratus, cirrus] = clouds;
        s.ok(
            "set_sky",
            json!({"cumulus": cumulus, "stratus": stratus, "cirrus": cirrus}),
        );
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
        let reply = (self.call(tool, args)).unwrap_or_else(|e| panic!("{tool} : {e}"));
        (reply.iter())
            .find_map(|c| match c {
                ToolContent::Text(t) => serde_json::from_str(t).ok(),
                _ => None,
            })
            .unwrap_or(Value::Null)
    }

    /// Capture vers `look` (direction) ; `None` sans GPU.
    fn shot(&mut self, name: &str, look: Vec3, fov: f32) -> Option<ImageData> {
        self.ok(
            "set_component",
            json!({"id": self.camera, "component": "Camera3d", "value": {
                "fov": fov, "target": (EYE + look * 10.0).to_array()
            }}),
        );
        let args = json!({
            "width": 960, "height": 540
        });
        let reply = match self.call("screenshot", args) {
            Ok(reply) => reply,
            Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("test GPU ignoré : {e}");
                return None;
            }
            Err(e) => panic!("{name} : {e}"),
        };
        let png = (reply.iter())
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
}

fn find<'a>(sky: &'a Value, list: &str, name: &str) -> &'a Value {
    (sky[list].as_array().unwrap().iter())
        .find(|v| v["name"] == name)
        .unwrap_or_else(|| panic!("{name} absent : {}", sky[list]))
}

fn direction(body: &Value) -> Vec3 {
    let v = |i: usize| body["direction"][i].as_f64().unwrap() as f32;
    Vec3::new(v(0), v(1), v(2))
}

const CLEAR: [f32; 3] = [0.0; 3];

/// Part (0 à 255) du canal le plus vif, au point de l'image où se trouve `body`.
fn brightest(image: &ImageData, look: Vec3, fov: f32, body: Vec3, around: i32) -> u8 {
    let (w, h) = (image.width() as f32, image.height() as f32);
    let right = look.cross(Vec3::Y).normalize();
    let up = right.cross(look);
    let scale = 0.5 * h / ((fov * 0.5).to_radians().tan() * body.dot(look));
    let x = (0.5 * w + body.dot(right) * scale) as i32;
    let y = (0.5 * h - body.dot(up) * scale) as i32;
    let mut best = 0;
    for (dx, dy) in (-around..=around).flat_map(|x| (-around..=around).map(move |y| (x, y))) {
        let at = ((y + dy) * image.width() as i32 + x + dx) as usize * 4;
        best = best.max(*image.rgba()[at..at + 3].iter().max().unwrap());
    }
    best
}

#[test]
fn the_sky_of_lyon_on_christmas_eve() {
    let mut s = Session::new(CLEAR);
    let asked = json!({"city": "Lyon", "date": "2026-12-24", "hour": 22});
    let sky = s.ok("place_sky", asked.clone());
    // Pleine lune à l'est, Orion au sud-est.
    assert_eq!(sky["moon"]["phase"], "pleine lune");
    assert_eq!(sky["moon"]["toward"], "est");
    let orion = direction(find(&sky, "constellations", "Orion"));
    assert!(orion.x > 0.3 && orion.z > 0.3, "{orion}");
    // Le même ciel se demande sans toucher à la scène, et la date suit la saison.
    let read = s.ok("visible_sky", json!({}));
    assert_eq!(read["stars"], sky["stars"]);
    assert_eq!(s.ok("get_environment", json!({}))["season"], "winter");
    let noon = s.ok("visible_sky", json!({"date": "2026-06-21", "hour": 12}));
    assert_eq!(noon["place"]["utc_offset"], 2.0);
    assert_eq!(noon["sun"]["visible"], true);
    assert_eq!(noon["stars"], json!([]));
    assert_eq!(s.ok("visible_sky", json!({}))["date"], "2026-12-24");

    let Some(image) = s.shot("lyon-orion", orion, 50.0) else {
        return;
    };
    // Chaque étoile annoncée est sur l'image, à sa place ; à côté, le ciel est noir.
    let mut checked = 0;
    for name in ["Bételgeuse", "Rigel", "Aldébaran"] {
        let star = direction(find(&sky, "stars", name));
        let there = brightest(&image, orion, 50.0, star, 2);
        let beside = (star + Vec3::new(0.0, 0.02, 0.0)).normalize();
        let sky_there = brightest(&image, orion, 50.0, beside, 2);
        assert!(
            there > sky_there.saturating_add(60),
            "{name} : {there} contre {sky_there}"
        );
        checked += 1;
    }
    assert_eq!(checked, 3);
}

#[test]
fn refusals_say_what_to_do() {
    let mut s = Session::new(CLEAR);
    let e = s.call("visible_sky", json!({})).unwrap_err();
    assert!(e.contains("place_sky"), "{e}");
    let e = s
        .call("place_sky", json!({"city": "Atlantide"}))
        .unwrap_err();
    assert!(e.contains("Lyon") && e.contains("latitude"), "{e}");
    let e = s
        .call("place_sky", json!({"city": "Lyon", "date": "2026-02-30"}))
        .unwrap_err();
    assert!(e.contains("2026"), "{e}");
    let e = s
        .call("set_heavens", json!({"moons": [{"size": 90}]}))
        .unwrap_err();
    assert!(e.contains("size") && e.contains("40"), "{e}");
}

#[test]
fn an_invented_world_has_two_moons_and_undoes() {
    let mut s = Session::new(CLEAR);
    s.ok("set_time_of_day", json!({"hour": 0, "day_length": 600}));
    let world = s.ok(
        "set_heavens",
        json!({
            "sun_size": 1.5, "sun_color": [1, 0.6, 0.35],
            "moons": [
                {"size": 6, "color": [1, 0.75, 0.55], "phase": 0.42, "tilt": 0},
                {"size": 2, "color": [0.6, 0.8, 1], "phase": 0.55, "tilt": 0}
            ]
        }),
    );
    let moons = world["moons"].as_array().unwrap();
    assert_eq!(moons.len(), 2);
    let look = (direction(&moons[0]) + direction(&moons[1])).normalize();
    if let Some(image) = s.shot("deux-lunes", look, 60.0) {
        for moon in moons {
            assert!(
                brightest(&image, look, 60.0, direction(moon), 3) > 120,
                "{moon}"
            );
        }
    }
    // Deux pas : la caméra de la capture, puis les lunes.
    s.ok("undo", json!({}));
    s.ok("undo", json!({}));
    let e = s.call("visible_sky", json!({})).unwrap_err();
    assert!(e.contains("place_sky"), "{e}");
}

/// Images à regarder : `SE_SHOT_DIR=dossier cargo test -p client --release --test
/// ciel_exact_mcp -- --ignored`, `SE_ONLY=nom` pour une seule.
#[test]
#[ignore = "galerie à regarder"]
fn gallery() {
    let only = std::env::var("SE_ONLY").unwrap_or_default();
    let mut s = Session::new(CLEAR);
    let mut show = |name: &str, args: Value, body: [&str; 2], fov: f32| {
        if !name.contains(&only) {
            return;
        }
        let sky = s.ok("place_sky", args);
        let at = match body {
            ["", _] => direction(&sky[body[1]]),
            [list, name] => direction(find(&sky, list, name)),
        };
        println!("{name} : {}", sky[body[1]]);
        s.shot(name, at, fov);
    };
    let figure = "constellations";
    show(
        "ete-sagittaire",
        json!({"city": "Lyon", "date": "2026-08-12", "hour": 23.5, "city_light": 0}),
        [figure, "Sagittaire"],
        75.0,
    );
    show(
        "ete-ourse",
        json!({"city": "Lyon", "date": "2026-08-12", "hour": 23.5, "city_light": 0}),
        [figure, "Grande Ourse"],
        50.0,
    );
    show(
        "croix-du-sud",
        json!({"city": "Sydney", "date": "2026-05-15", "hour": 21, "city_light": 0}),
        [figure, "Croix du Sud"],
        40.0,
    );
    show(
        "paris-orion",
        json!({"city": "Paris", "date": "2026-01-18", "hour": 22}),
        [figure, "Orion"],
        50.0,
    );
    show(
        "venus-au-crepuscule",
        json!({"city": "Lyon", "date": "2026-06-20", "hour": 22}),
        ["planets", "Vénus"],
        50.0,
    );
    show(
        "croissant",
        json!({"city": "Lyon", "date": "2026-04-19", "hour": 21.25}),
        ["", "moon"],
        12.0,
    );
    show(
        "eclipse-de-lune",
        json!({"city": "New York", "date": "2025-03-14", "hour": 2.98}),
        ["", "moon"],
        4.0,
    );
    show(
        "eclipse-de-soleil",
        json!({"latitude": 43.36, "longitude": -5.84, "utc_offset": 2, "date": "2026-08-12", "hour": 20.46}),
        ["", "sun"],
        40.0,
    );
    show(
        "eclipse-de-soleil-zoom",
        json!({"latitude": 43.36, "longitude": -5.84, "utc_offset": 2, "date": "2026-08-12", "hour": 20.46}),
        ["", "sun"],
        5.0,
    );
    show(
        "lune-de-jour",
        json!({"city": "Lyon", "date": "2026-10-02", "hour": 10.5}),
        ["", "moon"],
        12.0,
    );
}
