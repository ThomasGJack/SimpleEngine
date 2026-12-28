//! Validation phase 123, uniquement par MCP : une explosion de nuit éclaire sa fumée, ses
//! étincelles rebondissent au sol, et tout se règle et s'annule.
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
            engine: {
                let mut engine = Engine::new(20.0).unwrap();
                se_physics::install_physics3d(&mut engine, se_physics::Physics3dConfig::default())
                    .unwrap();
                engine
            },
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Linear),
            root,
        };
        s.ok(
            "create_entity",
            json!({"components": {
                "Name": "sol",
                "Model3d": {"model": "@plan", "tint": [0.35, 0.34, 0.32, 1.0]},
                "Transform3d": {"translation": [0, 0, 0], "scale": [60, 1, 60]}
            }}),
        );
        s.ok(
            "create_entity",
            json!({"components": {
                "Name": "mur",
                "Model3d": {"model": "@cube", "tint": [0.6, 0.35, 0.25, 1.0]},
                "Transform3d": {"translation": [-4.5, 1.5, -1.5], "scale": [2, 3, 2]}
            }}),
        );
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
        json_of(&reply)
    }

    /// Image et mesures de l'effet `id` ; `None` sans GPU.
    fn measure(&mut self, name: &str, args: Value) -> Option<(Value, ImageData)> {
        self.picture("fire_measure", name, args)
    }

    fn picture(&mut self, tool: &str, name: &str, args: Value) -> Option<(Value, ImageData)> {
        let reply = match self.call(tool, args) {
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
        let out = json_of(&reply);
        println!("{name} : {}", serde_json::to_string(&out).unwrap());
        Some((out, ImageData::from_png_bytes(&png, name).unwrap()))
    }
}

fn json_of(reply: &[ToolContent]) -> Value {
    reply
        .iter()
        .find_map(|c| match c {
            ToolContent::Json(v) => Some(v.clone()),
            ToolContent::Text(t) => serde_json::from_str(t).ok(),
            ToolContent::Png(_) => None,
        })
        .unwrap_or(Value::Null)
}

fn number(v: &Value, path: &str) -> f64 {
    v.pointer(path)
        .and_then(Value::as_f64)
        .unwrap_or_else(|| panic!("« {path} » absent de {v}"))
}

/// Luminance moyenne (0 à 255) d'un rectangle donné en parts de l'image.
fn luminance(image: &ImageData, x: [f32; 2], y: [f32; 2]) -> f32 {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let span = |r: [f32; 2], n: usize| (r[0] * n as f32) as usize..(r[1] * n as f32) as usize;
    let (mut sum, mut count) = (0.0, 0.0);
    for row in span(y, h) {
        for col in span(x, w) {
            let p = &image.rgba()[(row * w + col) * 4..][..3];
            sum += 0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2]);
            count += 1.0;
        }
    }
    sum / count
}

#[test]
fn a_night_explosion_lights_its_smoke_and_its_sparks_bounce() {
    let mut s = Session::new();
    s.ok("set_time_of_day", json!({"hour": 23.5, "day_length": 0}));
    let made = s.ok(
        "fire_create",
        json!({"text": "une explosion de nuit avec des étincelles", "position": [0, 0, 0]}),
    );
    let id = made["id"].as_u64().unwrap();
    assert_eq!(made["sparks"], json!(true));
    assert!(made["advice"].as_str().unwrap().contains("set_time_of_day"));
    let view = |age: f64| {
        json!({"id": id, "age": age, "eye": [0, 3.2, 12], "look_at": [0, 2.8, 0],
               "width": 640, "height": 360})
    };
    let Some((_, dark)) = s.measure("nuit_avant", view(0.0)) else {
        return;
    };
    let (ball, bright) = s.measure("explosion_0_5", view(0.5)).unwrap();
    // Le feu éclaire la scène et sa fumée.
    assert!(number(&ball, "/measured/heat_kw") > 500.0, "{ball}");
    assert!(number(&ball, "/measured/light/0") > 1.0);
    let ground = |i: &ImageData| luminance(i, [0.12, 0.3], [0.8, 0.95]);
    assert!(
        ground(&bright) > ground(&dark) + 10.0,
        "sol {} puis {}",
        ground(&dark),
        ground(&bright)
    );
    // Plus tard : de la fumée encore éclairée, et des étincelles qui remontent du sol.
    let (late, _) = s.measure("explosion_1_6", view(1.6)).unwrap();
    assert!(number(&late, "/measured/smoke_grams") > 5.0, "{late}");
    assert!(number(&late, "/sparks/alive") > 200.0);
    assert!(number(&late, "/sparks/rebounding") > 20.0, "{late}");
    assert!(number(&late, "/sparks/lowest") > -0.05, "{late}");
    // Sans éclairage par les flammes, la même fumée est sombre.
    s.ok("fire_set", json!({"id": id, "settings": {"light": false}}));
    let (_, unlit) = s.measure("explosion_sans_lumiere", view(0.5)).unwrap();
    let (lit, unlit) = (ground(&bright), ground(&unlit));
    // La boule éclaire le sol de 10 niveaux sur 255, à un dixième près.
    assert!(unlit < lit - 9.0, "sol {unlit} sans lumière, {lit} avec");
    s.ok("undo", json!({}));
    let (_, again) = s.measure("explosion_annulee", view(0.5)).unwrap();
    assert!(again.rgba() == bright.rgba(), "mesure non reproductible");
    s.ok("undo", json!({}));
    assert!(
        s.call("fire_measure", view(0.5)).is_err(),
        "création annulée"
    );
}

#[test]
fn a_campfire_follows_the_laws_and_can_be_put_out() {
    let mut s = Session::new();
    s.ok("set_time_of_day", json!({"hour": 22, "day_length": 0}));
    let made = s.ok(
        "fire_create",
        json!({"text": "feu de camp", "settings": {"wind": [0, 0, 0]}}),
    );
    let id = made["id"].as_u64().unwrap();
    let Some((fire, _)) = s.measure("feu_de_camp", json!({"id": id, "age": 5})) else {
        return;
    };
    let heat = number(&fire, "/measured/heat_kw");
    assert!((heat - 100.0).abs() < 25.0, "{heat} kW au lieu de 100");
    assert!(number(&fire, "/measured/hottest_celsius") > 600.0);
    // Réglage partiel, champ inconnu refusé avec la liste des champs.
    let set = s.ok(
        "fire_set",
        json!({"id": id, "settings": {"soot": 0.1}, "sparks": true}),
    );
    assert!((number(&set, "/fire/soot") - 0.1).abs() < 1e-6 && set["sparks"] == json!(true));
    let error = s
        .call("fire_set", json!({"id": id, "settings": {"puissance": 3}}))
        .unwrap_err();
    assert!(error.contains("power (kW"), "{error}");
    let error = s
        .call("fire_create", json!({"text": "licorne"}))
        .unwrap_err();
    assert!(error.contains("feu de camp"), "{error}");
    let flames = number(&fire, "/measured/flame_height");
    let expected = number(&fire, "/expected_flame_height");
    assert!(
        (0.5..1.8).contains(&(flames / expected)),
        "{flames} m pour {expected}"
    );
    // Éteint : la scène suit au fil du jeu.
    s.ok("pause", json!({}));
    s.ok("step", json!({"n": 40}));
    s.ok("fire_set", json!({"id": id, "enabled": false}));
    s.ok("step", json!({"n": 60}));
    let shot = json!({"eye": [0, 1.5, 6], "look_at": [0, 1, 0], "width": 480, "height": 270});
    s.call("screenshot", shot).unwrap();
    let reports = s
        .engine
        .world
        .get_resource::<se_ecs::SmokeFireReports>()
        .unwrap();
    assert!(
        reports.0.iter().all(|(_, r)| r.heat_kw < 1.0),
        "{reports:?}"
    );
}

/// Phase 191 : « allume un feu de camp et vérifie-le », de jour comme de nuit.
#[test]
fn a_campfire_is_checked_against_real_fires_by_day_and_night() {
    let mut s = Session::new();
    let id = s.ok("fire_create", json!({"text": "feu de camp"}))["id"].clone();
    let mut lights = Vec::new();
    for (name, hour) in [("feu_verifie_jour", 14), ("feu_verifie_nuit", 23)] {
        s.ok("set_time_of_day", json!({"hour": hour, "day_length": 0}));
        // Relevé court : le tableau de fidélité fait le long.
        let ask = json!({"id": id, "seconds": 6});
        let Some((out, image)) = s.picture("fire_check", name, ask) else {
            return;
        };
        let checks = out["checks"].as_array().unwrap();
        assert_eq!(checks.len(), 12, "{out}");
        let height = checks.iter().find(|c| c["unit"] == "m").unwrap();
        assert!((number(height, "/law") - 1.01).abs() < 0.03, "{height}");
        assert!(number(height, "/gap_percent").abs() < 30.0, "{height}");
        let near = checks.iter().filter(|c| {
            let gap = number(c, "/gap_percent");
            (-45.0..50.0).contains(&gap)
        });
        assert!(near.count() >= 11, "{out}");
        assert!(out["profile"].as_array().unwrap().len() > 30);
        assert!(out["advice"].to_string().contains("moins de 30 s"));
        // Les flammes se voient au milieu de l'image, même en plein jour.
        let flame = luminance(&image, [0.42, 0.58], [0.45, 0.8]);
        let side = luminance(&image, [0.05, 0.2], [0.45, 0.8]);
        assert!(flame > side + 8.0, "{name} : {flame} contre {side}");
        // Même feu, même instant : sa lumière suit l'heure, sans attendre que la partie avance.
        let ask = json!({"id": id, "age": 5, "image": false});
        let out = s.ok("fire_measure", ask);
        lights.push(number(&out, "/measured/light/0"));
    }
    assert!(lights[1] > 10.0 * lights[0], "{lights:?}");
    let boom = s.ok("fire_create", json!({"text": "explosion"}))["id"].clone();
    let error = s.call("fire_check", json!({"id": boom})).unwrap_err();
    assert!(error.contains("fire_measure"), "{error}");
}

#[test]
fn the_example_scene_burns() {
    let mut s = Session::new();
    s.ok(
        "load_scene",
        json!({"path": "scenes/explosion_nuit.sescene"}),
    );
    s.ok("set_render_quality", json!({"quality": "low"}));
    let id_of = |s: &mut Session, name: &str| {
        let world = &mut s.engine.world;
        world
            .query::<(&se_ecs::EntityId, &se_ecs::Name)>()
            .iter(world)
            .find(|(_, n)| n.0 == name)
            .map(|(id, _)| id.0)
            .unwrap()
    };
    for (name, age, heat) in [("feu de camp", 5.0, 40.0), ("explosion", 0.9, 500.0)] {
        let id = id_of(&mut s, name);
        let view = json!({"id": id, "age": age, "eye": [0, 3.2, 13], "look_at": [0, 2.4, 0],
                          "width": 960, "height": 540});
        let Some((out, _)) = s.measure(&format!("scene_{}", name.replace(' ', "_")), view) else {
            return;
        };
        assert!(number(&out, "/measured/heat_kw") > heat, "{out}");
    }
}
