//! Validation phase 210, uniquement par MCP : l'exposition automatique donne les EV connus du
//! plein soleil, d'un ciel très couvert et d'une maison le soir, et « fais un portrait à 85 mm
//! f/1,8 au coucher du soleil » rend la photo et ses réglages. Rendu GPU réel ; sans GPU : ignoré,
//! sauf si `SE_REQUIRE_GPU=1`. `SE_SHOT_DIR=dossier` enregistre les photos.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::PhotoCamera;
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

/// Photo et réglages rendus par un outil.
struct Photo {
    image: ImageData,
    used: Value,
    words: String,
}

impl Photo {
    fn ev(&self) -> f64 {
        self.used["ev"].as_f64().unwrap()
    }

    /// Clarté moyenne (0 à 255).
    fn mean(&self) -> f64 {
        let data = self.image.rgba();
        data.as_chunks::<4>()
            .0
            .iter()
            .map(|p| f64::from(p[1]))
            .sum::<f64>()
            / (data.len() / 4) as f64
    }
}

impl Session {
    fn new() -> Self {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Linear),
            root,
        }
    }

    fn load(scene: &str) -> Self {
        let mut s = Self::new();
        s.ok(
            "load_scene",
            json!({"path": format!("scenes/lumiere/{scene}.sescene")}),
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

    fn ok(&mut self, tool: &str, args: Value) {
        self.call(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"));
    }

    /// `None` sans GPU.
    fn photo(&mut self, name: &str, mut args: Value) -> Option<Photo> {
        for (key, value) in [("width", 480), ("height", 270)] {
            if args.get(key).is_none() {
                args[key] = json!(value);
            }
        }
        let reply = match self.call("photo_capture", args) {
            Ok(reply) => reply,
            Err(e)
                if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1")
                    && e.contains("capture") =>
            {
                eprintln!("test GPU ignoré : {e}");
                return None;
            }
            Err(e) => panic!("{name} : {e}"),
        };
        let mut photo = None;
        let (mut used, mut words) = (Value::Null, String::new());
        for content in reply {
            match content {
                ToolContent::Png(png) => {
                    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
                        std::fs::create_dir_all(&dir).unwrap();
                        let path = PathBuf::from(dir).join(format!("{name}.png"));
                        std::fs::write(path, &png).unwrap();
                    }
                    photo = Some(ImageData::from_png_bytes(&png, name).unwrap());
                }
                ToolContent::Text(text) => match serde_json::from_str(&text) {
                    Ok(value) => used = value,
                    Err(_) => words = text,
                },
                _ => {}
            }
        }
        eprintln!(
            "{name} : {words} (scène {}, EV {})",
            used["scene_ev"], used["ev"]
        );
        Some(Photo {
            image: photo.unwrap(),
            used,
            words,
        })
    }

    /// Échelle réelle de lumière, en qualité moyenne : la mesure ne change presque pas, l'essai
    /// va bien plus vite.
    fn real_light(&mut self) {
        self.ok(
            "set_render_quality",
            json!({"quality": "medium", "keep_overrides": true}),
        );
        self.ok(
            "set_render_effect",
            json!({"effect": "light_scale", "settings": "real"}),
        );
    }
}

#[test]
fn a_sunny_day_is_ev_15_and_a_dark_sky_ev_12() {
    let mut s = Session::load("exterieur_soleil");
    s.real_light();
    s.ok("set_time_of_day", json!({"hour": 13}));
    let auto = json!({"adaptation": "camera", "eye": [7, 2, 7], "look_at": [0, 0.8, -3]});
    let Some(sun) = s.photo("plein-soleil", auto.clone()) else {
        return;
    };
    assert!((sun.ev() - 15.0).abs() < 0.5, "{}", sun.words);
    // L'orage est le ciel fixe le plus couvert.
    s.ok("set_weather", json!({"weather": "storm"}));
    let dark = s.photo("ciel-couvert", auto).unwrap();
    assert!((dark.ev() - 12.0).abs() < 0.5, "{}", dark.words);
    // Bien exposées toutes les deux, sans rien régler.
    for photo in [&sun, &dark] {
        assert!((80.0..175.0).contains(&photo.mean()), "{}", photo.mean());
    }
}

#[test]
fn a_house_in_the_evening_is_ev_5_to_7() {
    let mut s = Session::load("piece_reference_nuit");
    s.real_light();
    // Le plafonnier de la pièce de référence donne 3 000 lumens : le calcul indépendant de ses
    // 576 zones, moyenné comme par la cellule, fait 7,1 EV, et l'appareil le retrouve.
    let Some(bright) = s.photo("piece-de-reference", json!({"adaptation": "camera"})) else {
        return;
    };
    assert!((bright.ev() - 7.14).abs() < 0.25, "{}", bright.words);
    // Une pièce de tous les jours : une ampoule de 806 lumens (60 W d'autrefois).
    let world = &mut s.engine.world;
    let lamp = (world
        .query::<(&se_ecs::EntityId, &se_ecs::PointLight)>()
        .iter(world)
        .next())
    .map(|(id, _)| id.0)
    .unwrap();
    s.ok(
        "set_component",
        json!({"id": lamp, "component": "PointLight", "value": {"lumens": 806.0}}),
    );
    let room = s
        .photo("maison-le-soir", json!({"adaptation": "camera"}))
        .unwrap();
    assert!((5.0..=7.0).contains(&room.ev()), "{}", room.words);
}

#[test]
fn a_portrait_at_sunset_by_mcp() {
    let mut s = Session::load("exterieur_soleil");
    s.real_light();
    s.ok(
        "create_entity",
        json!({"components": {
            "Name": "Alice",
            "Model3d": {"model": "models/personnage.glb"},
            "Transform3d": {"translation": [2.5, 0, 2]}
        }}),
    );
    let before = s
        .engine
        .world
        .query::<&se_ecs::Environment>()
        .iter(&s.engine.world)
        .next()
        .copied();
    let Some(photo) = s.photo(
        "portrait-85mm",
        json!({"look": "portrait", "focal": 85, "aperture": "f/1.8", "subject": "Alice",
               "hour": "sunset", "width": 960, "height": 540}),
    ) else {
        return;
    };
    let used = &photo.used;
    assert!(
        (used["focal"].as_f64().unwrap() - 85.0).abs() < 0.1,
        "{used}"
    );
    assert!(
        (used["aperture"].as_f64().unwrap() - 1.8).abs() < 0.03,
        "{used}"
    );
    assert!(
        (1.0..6.0).contains(&used["focus"].as_f64().unwrap()),
        "{used}"
    );
    assert!(photo.words.contains("85 mm, f/1,8"), "{}", photo.words);
    // La photo n'a rien changé dans la scène.
    let after = s
        .engine
        .world
        .query::<&se_ecs::Environment>()
        .iter(&s.engine.world)
        .next()
        .copied();
    assert_eq!(before, after);
    assert!(
        s.engine
            .world
            .query::<&PhotoCamera>()
            .iter(&s.engine.world)
            .next()
            .is_none()
    );
    let error = s
        .call(
            "photo_capture",
            json!({"look": "portrait", "subject": "Bob"}),
        )
        .map(|_| ())
        .unwrap_err();
    assert!(error.contains("Alice"), "{error}");
}

#[test]
fn four_buttons_are_enough_by_day_and_by_night() {
    for (scene, name) in [("exterieur_soleil", "jour"), ("rue_mouillee_nuit", "nuit")] {
        let mut s = Session::load(scene);
        s.real_light();
        for look in ["game", "portrait", "landscape", "cinema"] {
            let Some(photo) = s.photo(&format!("{look}-{name}"), json!({"look": look})) else {
                return;
            };
            let mean = photo.mean();
            eprintln!("clarté moyenne {mean:.0}");
            let fair = if name == "jour" {
                60.0..190.0
            } else {
                15.0..170.0
            };
            assert!(fair.contains(&mean), "{look}, {name} : {mean}");
        }
    }
}

#[test]
fn the_scene_camera_is_set_by_mcp_and_undone() {
    let mut s = Session::new();
    s.ok(
        "create_entity",
        json!({"components": {"Name": "caméra", "Camera3d": {}, "Transform3d": {}}}),
    );
    s.ok("photo_camera", json!({"look": "cinema", "shutter": "1/50"}));
    let read = |s: &mut Session| {
        let world = &mut s.engine.world;
        world.query::<&PhotoCamera>().iter(world).next().cloned()
    };
    let camera = read(&mut s).unwrap();
    assert_eq!((camera.shutter, camera.focal), (Some(0.02), Some(50.0)));
    // Un réglage seul garde les autres.
    s.ok("photo_camera", json!({"iso": 800}));
    assert_eq!(read(&mut s).unwrap().shutter, Some(0.02));
    s.ok("undo", json!({}));
    s.ok("undo", json!({}));
    assert_eq!(read(&mut s), None);
}
