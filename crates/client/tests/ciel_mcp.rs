//! Validation phase 159, uniquement par MCP : un orage traverse la carte et arrose une ville
//! avant l'autre, le tonnerre suit l'éclair, le sol se mouille puis sèche, et un cumulus naît
//! et s'efface sans saut.
//! Rendu GPU réel ; sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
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
    fn new() -> Self {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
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
        s.ok("set_render_quality", json!({"quality": "low"}));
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

    /// Capture depuis le sol vers `look` ; `None` sans GPU.
    fn shot(&mut self, name: &str, look: [f32; 3]) -> Option<ImageData> {
        let args = json!({
            "width": 480, "height": 270, "eye": [0, 2, 6], "look_at": look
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

/// « Fais passer un orage de la ville ouest vers la ville est. »
#[test]
fn a_storm_waters_the_west_town_first_and_everything_undoes() {
    let mut s = Session::new();
    let r = s.ok(
        "add_weather",
        json!({
            "kind": "storm", "x": -20000, "z": 0, "to_x": 20000, "to_z": 0,
            "speed": 15, "grown": true
        }),
    );
    assert_eq!(r["systems"].as_array().unwrap().len(), 1, "{r}");
    let forecast = s.ok(
        "sky_forecast",
        json!({"places": [[-8000, 0], [8000, 0], [0, 15000]], "minutes": 60}),
    );
    let places = forecast["places"].as_array().unwrap();
    let start = |i: usize| places[i]["rain_starts"].as_f64();
    let (west, east) = (start(0).unwrap(), start(1).unwrap());
    // 16 km à 15 m/s : un peu moins de dix-huit minutes entre les deux villes.
    assert!(
        ((east - west) - 16_000.0 / 15.0).abs() < 120.0,
        "{west} {east}"
    );
    assert!(start(2).is_none(), "loin du trajet, il ne pleut pas");
    // Le tonnerre met 3 s par kilomètre, à 0,2 s près.
    let strikes: Vec<&Value> = places
        .iter()
        .flat_map(|p| p["strikes"].as_array().unwrap())
        .collect();
    assert!(strikes.len() > 4, "{} éclairs", strikes.len());
    for strike in strikes {
        let km = strike["meters"].as_f64().unwrap() / 1000.0;
        let delay = strike["thunder_delay"].as_f64().unwrap();
        assert!((delay / km - 3.0).abs() < 0.2, "{delay} s pour {km} km");
    }

    // Ce qui est prévu arrive : dix minutes de ciel en dix secondes.
    s.ok("set_sky", json!({"speed": 60}));
    s.wait((west as f32 - 60.0) / 60.0);
    let at = |s: &mut Session, x: i32| s.ok("get_sky", json!({"x": x, "z": 0}))["here"].clone();
    assert!(at(&mut s, -8000)["rain"].as_f64().unwrap() < 0.6);
    s.wait(5.0);
    assert!(at(&mut s, -8000)["rain"].as_f64().unwrap() > 10.0);
    assert!(at(&mut s, 8000)["rain"].as_f64().unwrap() < 0.1);
    // Au bord de l'averse, l'air froid souffle ; l'autre ville n'en sent rien.
    se_wind::refresh_field(&mut s.engine.world);
    let points: Vec<[i32; 3]> = (-12..=8).map(|km| [km * 1000, 10, 0]).collect();
    let winds = s.ok("wind_state", json!({ "at": points }))["at"].clone();
    let blow: Vec<f64> = winds
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["storm_outflow"].as_f64().unwrap())
        .collect();
    assert!(blow.iter().any(|v| *v > 8.0), "{blow:?}");
    assert!(blow[20] < 0.1, "{blow:?}");
    assert!(at(&mut s, -8000)["ground_water_mm"].as_f64().unwrap() > 0.3);
    assert_eq!(at(&mut s, 8000)["ground_water_mm"], 0.0);
    s.wait(((east - west) as f32) / 60.0);
    assert!(at(&mut s, 8000)["rain"].as_f64().unwrap() > 10.0);
    // Deux heures plus tard, au soleil de midi : tout est sec.
    s.wait(150.0);
    assert_eq!(at(&mut s, -8000)["ground_water_mm"], 0.0);

    // Tout s'annule, dans l'ordre.
    s.ok("undo", json!({}));
    s.ok("undo", json!({}));
    let gone = s.call("get_sky", json!({})).unwrap();
    assert!(matches!(&gone[0], ToolContent::Text(t) if t.contains("pas de ciel vivant")));
}

#[test]
fn errors_tell_what_exists() {
    let mut s = Session::new();
    let e = s
        .call("add_weather", json!({"kind": "tornade", "x": 0, "z": 0}))
        .unwrap_err();
    assert!(e.contains("shower") && e.contains("storm"), "{e}");
    s.ok("add_weather", json!({"kind": "shower", "x": 0, "z": 0}));
    let e = s.call("remove_weather", json!({"id": 9})).unwrap_err();
    assert!(e.contains("[1]"), "{e}");
    let e = s.call("set_sky", json!({"humidity": 3})).unwrap_err();
    assert!(e.contains("humidity"), "{e}");
}

/// Luminance moyenne du quart droit de l'image : le sol, loin du reflet du soleil.
fn ground(image: &ImageData) -> f32 {
    let (w, h) = (image.width(), image.height());
    let mut sum = 0.0;
    for y in 0..h {
        for x in w * 3 / 4..w {
            let [r, g, b, _] = image.pixel(x, y).unwrap();
            sum += 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
        }
    }
    sum / (h * (w - w * 3 / 4)) as f32
}

#[test]
fn the_rain_darkens_the_ground_then_it_dries() {
    let mut s = Session::new();
    s.ok("set_time_of_day", json!({"hour": 14, "day_length": 0}));
    s.ok(
        "set_sky",
        json!({"cumulus": 0.1, "stratus": 0, "cirrus": 0, "speed": 60}),
    );
    let look = [0.0, 1.0, -14.0];
    // Exposition fixe : sinon l'image s'éclaircit quand le sol s'assombrit.
    s.ok(
        "set_render_effect",
        json!({"effect": "exposure", "settings": {"auto": false, "compensation": 0.0}}),
    );
    // La couleur se juge de haut : à plat, un sol mouillé reflète le ciel.
    let down = [0.0, 0.0, 5.0];
    s.shot("sec_au_loin", look);
    let Some(dry) = s.shot("sol_sec", down) else {
        return;
    };
    s.ok(
        "add_weather",
        json!({"kind": "shower", "x": 0, "z": 0, "to_x": 9000, "to_z": 0,
               "speed": 8, "minutes": 25, "rain": 25, "grown": true}),
    );
    s.wait(1.5);
    s.shot("averse", look);
    // L'averse est partie : le sol est encore mouillé, le ciel est redevenu clair.
    s.wait(14.5);
    let here = s.ok("get_sky", json!({"x": 0, "z": 0}))["here"].clone();
    assert!(here["rain"].as_f64().unwrap() < 0.1, "{here}");
    assert!(here["ground_water_mm"].as_f64().unwrap() > 0.2, "{here}");
    s.shot("mouille_au_loin", look);
    let wet = s.shot("sol_mouille", down).unwrap();
    s.wait(90.0);
    let again = s.shot("sol_seche", down).unwrap();
    let (dry, wet, again) = (ground(&dry), ground(&wet), ground(&again));
    println!("sol sec {dry:.0}, mouillé {wet:.0}, séché {again:.0}");
    assert!(wet < 0.8 * dry, "mouillé {wet}, sec {dry}");
    assert!((again - dry).abs() < 0.06 * dry, "séché {again}, sec {dry}");
}

/// « Montre-moi des nuages qui se forment en accéléré » : d'une image à l'autre, aucun saut.
#[test]
fn clouds_form_and_fade_without_a_visible_jump() {
    let mut s = Session::new();
    s.ok("set_time_of_day", json!({"hour": 14, "day_length": 0}));
    s.ok("set_wind", json!({"x": 0, "z": 0}));
    s.ok(
        "set_sky",
        json!({"cumulus": 0.35, "stratus": 0, "cirrus": 0, "speed": 60}),
    );
    // Une image toutes les 3 s de ciel, comme en jeu à 20 images par seconde.
    let look = [0.0, 9.0, -14.0];
    let Some(mut last) = s.shot("cumulus_000", look) else {
        return;
    };
    let first = last.clone();
    let gap = |a: &ImageData, b: &ImageData| -> f32 {
        a.rgba()
            .iter()
            .zip(b.rgba())
            .map(|(x, y)| f32::from(x.abs_diff(*y)))
            .sum::<f32>()
            / a.rgba().len() as f32
    };
    let mut steps = Vec::new();
    for i in 1..=12 {
        s.wait(0.05);
        let now = s.shot(&format!("cumulus_{i:03}"), look).unwrap();
        steps.push(gap(&last, &now));
        last = now;
    }
    // Dix minutes plus tard, ce ne sont plus les mêmes nuages.
    s.wait(10.0);
    let later = s.shot("cumulus_fin", look).unwrap();
    let whole = gap(&first, &later);
    let most = steps.iter().copied().fold(0.0, f32::max);
    println!("d'une image à l'autre : {most:.2} au plus ; en dix minutes : {whole:.2}");
    assert!(whole > 4.0, "le ciel n'a pas changé : {whole}");
    assert!(most < 0.25 * whole, "{steps:?} contre {whole}");
}

#[test]
fn the_example_scene_shows_a_storm() {
    let mut s = Session::new();
    s.ok("load_scene", json!({"path": "scenes/orage.sescene"}));
    s.ok("set_render_quality", json!({"quality": "low"}));
    let sky = s.ok("get_sky", json!({}));
    assert_eq!(sky["systems"][0]["kind"], "storm", "{sky}");
    let view = json!({
        "width": 960, "height": 540, "eye": [0, 3, 22], "look_at": [-14, 9, -8]
    });
    if s.call("screenshot", view.clone()).is_err() {
        return;
    }
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        for content in s.call("screenshot", view).unwrap() {
            if let ToolContent::Png(png) = content {
                std::fs::write(PathBuf::from(&dir).join("orage.png"), png).unwrap();
            }
        }
    }
}

/// Phase 106 : la Voûte se règle par MCP, une valeur impossible est refusée avec les champs
/// attendus, et une capture isolée ne change pas d'un pixel, quel que soit le réglage.
#[test]
fn the_vault_is_set_by_mcp_and_leaves_captures_alone() {
    let mut s = Session::new();
    s.ok("set_time_of_day", json!({"hour": 14, "day_length": 0}));
    s.ok("set_wind", json!({"x": 0, "z": 0}));
    s.ok(
        "set_sky",
        json!({"cumulus": 0.35, "stratus": 0, "cirrus": 0}),
    );

    let set = |s: &mut Session, settings: Value| {
        s.ok(
            "set_render_effect",
            json!({"effect": "sky", "settings": settings}),
        )
    };
    let light = set(&mut s, json!({"resolution": 2, "refresh": 4, "bounces": 8}));
    assert_eq!(
        light["sky"],
        json!({"resolution": 2, "refresh": 4, "bounces": 8})
    );
    let look = [0.0, 9.0, -14.0];
    let vaulted = s.shot("voute", look);

    let off = set(&mut s, json!({"enabled": false}));
    assert_eq!(off["sky"]["enabled"], json!(false));
    if let (Some(vaulted), Some(whole)) = (vaulted, s.shot("voute_coupee", look)) {
        assert_eq!(vaulted.rgba(), whole.rgba());
    }

    s.ok("undo", json!({}));
    let seen = s.ok("get_render_settings", json!({}));
    assert_eq!(
        seen["scene_settings"]["sky"],
        json!({"resolution": 2, "refresh": 4, "bounces": 8})
    );

    let wrong = s
        .call(
            "set_render_effect",
            json!({"effect": "sky", "settings": {"refresh": "vite"}}),
        )
        .unwrap_err();
    assert!(
        wrong.contains("sky") && wrong.contains("refresh"),
        "{wrong}"
    );
}
