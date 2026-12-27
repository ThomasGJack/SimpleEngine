//! Validation phase 206, uniquement par MCP : vieillir, rayer, nettoyer, et le voir.
//! Rendu GPU réel ; sans GPU, les images sont ignorées, sauf si `SE_REQUIRE_GPU=1`.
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

type Answer = (Value, Vec<ImageData>);

impl Session {
    fn new() -> Self {
        // Modèles et véhicules s'écrivent dans un dossier d'essai.
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("se-usure-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut s = Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Linear),
            root,
        };
        s.put("sol", "@plan", [0.0, 0.0, 0.0], [400.0, 1.0, 400.0], None);
        s.ok("set_time_of_day", json!({"hour": 11, "day_length": 0}));
        // Même préréglage sur toutes les machines.
        s.ok("set_render_quality", json!({"quality": "medium"}));
        s
    }

    /// Pose un objet, et renvoie son identifiant.
    fn put(
        &mut self,
        name: &str,
        model: &str,
        at: [f32; 3],
        scale: [f32; 3],
        material: Option<&str>,
    ) -> u64 {
        let made = self.ok(
            "create_entity",
            json!({"components": {
                "Name": name,
                "Model3d": {"model": model},
                "Transform3d": {"translation": at, "scale": scale}
            }}),
        );
        let id = made["id"].as_u64().unwrap();
        if let Some(material) = material {
            self.ok("matter_apply", json!({"id": id, "material": material}));
        }
        id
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

    /// Résultat et images d'un outil ; `shots` : noms des images enregistrées.
    fn see(&mut self, tool: &str, args: Value, shots: &[&str]) -> Answer {
        let reply = self
            .call(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"));
        let mut value = Value::Null;
        let mut images = Vec::new();
        for content in reply {
            match content {
                ToolContent::Json(v) if value.is_null() => value = v,
                ToolContent::Text(t) if value.is_null() => {
                    value = serde_json::from_str(&t).unwrap_or_default();
                }
                ToolContent::Png(png) => {
                    let name = shots.get(images.len()).copied().unwrap_or(tool);
                    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
                        std::fs::create_dir_all(&dir).unwrap();
                        let path = PathBuf::from(dir).join(format!("{name}.png"));
                        std::fs::write(path, &png).unwrap();
                    }
                    images.push(ImageData::from_png_bytes(&png, name).unwrap());
                }
                _ => {}
            }
        }
        if std::env::var("SE_REQUIRE_GPU").as_deref() == Ok("1") {
            assert_eq!(images.len(), shots.len(), "{tool} : images");
        }
        (value, images)
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        self.see(tool, args, &[]).0
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn of(v: &Value, key: &str) -> f64 {
    v[key].as_f64().unwrap_or_else(|| panic!("{key} : {v}"))
}

/// Écart moyen entre deux images (0 à 255).
fn gap(a: &ImageData, b: &ImageData) -> f64 {
    let sum: u64 = (a.rgba().iter().zip(b.rgba()))
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    sum as f64 / a.rgba().len() as f64
}

/// « Vieillis cette grange de vingt ans » : avant, après et la mesure.
#[test]
fn a_barn_grows_twenty_years_older() {
    let mut s = Session::new();
    let barn = s.put(
        "grange",
        "@cube",
        [0.0, 2.0, 0.0],
        [8.0, 4.0, 6.0],
        Some("wood_european_larch"),
    );
    for (name, at, size) in [
        ("toit gauche", [-2.2, 4.9, 0.0], [5.2, 0.1, 6.8]),
        ("porte", [-4.08, 1.3, 0.0], [0.1, 2.6, 2.4]),
    ] {
        s.put(name, "@cube", at, size, Some("steel"));
    }
    let (out, images) = s.see(
        "wear_age",
        json!({"id": barn, "radius": 8, "text": "vieillis cette grange de vingt ans"}),
        &["grange-avant", "grange-apres"],
    );
    let objects = out["objects"].as_array().unwrap();
    let find = |name: &str| objects.iter().find(|o| o["name"] == name).unwrap();
    // Campagne : au plus 25 µm la première année (C2), et moins vite ensuite.
    let door = &find("porte")["after"];
    assert!((25.0..140.0).contains(&of(door, "loss")), "{door}");
    assert!(of(door, "tarnished") > 0.9, "{door}");
    assert!(of(&find("grange")["after"], "tarnished") > 0.5, "{out}");
    if let [before, after] = &images[..] {
        assert!(gap(before, after) > 4.0, "{}", gap(before, after));
    }
    // Tout s'annule d'un coup.
    s.ok("undo", json!({}));
    let left = s.ok("wear_state", json!({}));
    assert_eq!(left["objects"].as_array().unwrap().len(), 0, "{left}");
}

/// « Une vieille voiture rouillée » suffit ; elle est moins solide qu'une neuve, et se nettoie.
#[test]
fn an_old_rusty_car_from_one_sentence() {
    let mut s = Session::new();
    let car = s.ok(
        "vehicle_design",
        json!({"name": "epave", "text": "une vieille voiture bleue rouillée et couverte de boue", "position": [0, 0, 0]}),
    );
    assert!(of(&car["wear"]["state"], "tarnished") > 0.1, "{car}");
    let id = car["id"].as_u64().unwrap();
    let strength = of(&car["wear"]["state"], "strength");
    assert!((0.3..0.99).contains(&strength), "{strength}");
    let (washed, _) = s.see(
        "wear_clean",
        json!({"id": id, "method": "jet"}),
        &["voiture-boue", "voiture-rouillee"],
    );
    let (before, after) = (
        &washed["objects"][0]["before"],
        &washed["objects"][0]["after"],
    );
    assert!(of(after, "mud") < 0.25 * of(before, "mud"), "{washed}");
    assert_eq!(of(after, "tarnished"), of(before, "tarnished"));
    let (new, _) = s.see(
        "wear_clean",
        json!({"id": id, "method": "paint"}),
        &["voiture-rouillee-2", "voiture-repeinte"],
    );
    assert!(of(&new["objects"][0]["after"], "tarnished") < 0.01, "{new}");
}

/// Une clé raye la peinture et l'aluminium, pas le verre.
#[test]
fn a_key_marks_what_is_softer() {
    let mut s = Session::new();
    for (k, (material, marked)) in [("aluminium_alloy", true), ("glass", false)]
        .into_iter()
        .enumerate()
    {
        let at = [4.0 * k as f32, 1.0, 0.0];
        let id = s.put(material, "@cube", at, [2.0; 3], Some(material));
        let shots = [
            format!("cle-{material}-avant"),
            format!("cle-{material}-apres"),
        ];
        let (out, _) = s.see(
            "wear_scratch",
            json!({"id": id, "tool": "key", "force": 60, "length": 1.4}),
            &[&shots[0], &shots[1]],
        );
        let mark = &out["objects"][0]["mark"];
        assert_eq!(mark.is_object(), marked, "{material} : {out}");
    }
    // La peinture d'une voiture se raye aussi.
    let car = s.ok(
        "vehicle_spawn",
        json!({"preset": "berline", "position": [9, 0, 0]}),
    )["id"]
        .clone();
    let (out, _) = s.see(
        "wear_scratch",
        json!({"id": car, "tool": "key"}),
        &["cle-voiture-avant", "cle-voiture-apres"],
    );
    assert!(out["objects"][0]["mark"].is_object(), "{out}");
}

/// Les réglages arrêtent tout, et l'essai rend la norme.
#[test]
fn settings_and_trial_answer() {
    let mut s = Session::new();
    let set = s.ok("wear_settings", json!({"speed": 365, "place": "coast"}));
    assert_eq!((of(&set, "speed"), &set["on"]), (365.0, &json!(true)));
    let trial = s.ok("wear_trial", json!({}));
    let first: Vec<f64> = (trial["places"].as_array().unwrap().iter())
        .map(|p| p["loss_um"][0].as_f64().unwrap())
        .collect();
    let ranges = [
        (0.0, 1.3),
        (1.3, 25.0),
        (25.0, 50.0),
        (50.0, 80.0),
        (80.0, 200.0),
    ];
    for (loss, (low, high)) in first.iter().zip(ranges) {
        assert!((low..=high).contains(loss), "{loss} hors de {low} à {high}");
    }
    assert!(of(&trial, "live_or_catch_up_gap_percent") < 5.0, "{trial}");
    assert!(
        s.call("wear_age", json!({"id": 1, "text": "une voiture rouge"}))
            .is_err()
    );
}
