//! Critère de la phase 153 rejoué par MCP : reflet de l'eau selon Fresnel à 1 % près, glace
//! immergée à 90 %, acier au fond, huile au-dessus de l'eau, miel plus lent que l'eau dans le
//! rapport des viscosités, eau profonde bleue et verre d'eau clair avec les mêmes valeurs.
//! La partie rendu demande un GPU ; sans GPU : ignorée, sauf si `SE_REQUIRE_GPU=1`.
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
    capturer: Option<Capturer>,
    root: PathBuf,
}

impl Session {
    fn new(name: &str) -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics_components(&mut engine.registry).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_audio::register_audio_components(&mut engine.registry).unwrap();
        se_liquid::install_liquids(&mut engine);
        se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
        let root = std::env::temp_dir().join(format!("se-liquid153-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: None,
            root,
        }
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

    fn shot(&mut self, name: &str, eye: Value, at: Value, [width, height]: [u32; 2]) -> ImageData {
        let args = json!({ "width": width, "height": height, "eye": eye, "look_at": at });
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

    fn create(&mut self, components: Value) -> u64 {
        self.json("create_entity", json!({ "components": components }))["id"]
            .as_u64()
            .unwrap()
    }

    fn components(&mut self, id: u64) -> Value {
        {
            let world = &mut self.engine.world;
            let entity = se_command::entity_by_id(world, se_command::EntityId(id)).unwrap();
            json!(
                self.engine
                    .registry
                    .serialize_entity(world, entity)
                    .unwrap()
            )
        }
    }

    fn step(&mut self, seconds: f32) {
        self.call("step", json!({ "n": (seconds * 20.0) as u32 }))
            .unwrap();
    }

    /// `false` : pas de GPU, la partie rendu est ignorée.
    fn gpu(&mut self) -> bool {
        self.capturer = Some(Capturer::new(self.root.clone(), TextureFilter::Nearest));
        match self.call("screenshot", json!({ "width": 64, "height": 64 })) {
            Ok(_) => true,
            Err(e) => {
                assert!(
                    std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"),
                    "GPU requis (SE_REQUIRE_GPU=1) : {e}"
                );
                eprintln!("rendu ignoré : {e}");
                false
            }
        }
    }

    fn effect(&mut self, effect: &str, settings: Value) {
        self.json(
            "set_render_effect",
            json!({ "effect": effect, "settings": settings }),
        );
    }

    /// Image sans exposition automatique ni courbe de tons : un pixel vaut une lumière.
    fn measuring(&mut self) {
        for (effect, settings) in [
            ("bloom", json!({ "enabled": false })),
            ("color_grading", json!({ "enabled": false })),
            ("vignette", json!({ "enabled": false })),
            ("tonemap", json!("none")),
        ] {
            self.effect(effect, settings);
        }
    }

    fn object(&mut self, material: &str, at: [f32; 3], size: f32) -> u64 {
        let id = self.create(json!({
            "Name": material,
            "Transform3d": { "translation": at, "scale": [size, size, size], "rotation": [3.0, 20.0, 5.0] },
            "Model3d": { "model": "@cube" },
            "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } },
            "RigidBody3d": {}
        }));
        self.json("matter_apply", json!({ "id": id, "material": material }));
        id
    }

    fn submerged(&mut self, id: u64) -> f64 {
        self.json("liquid_state", json!({ "id": id }))["bodies"][0]["submerged_percent"]
            .as_f64()
            .unwrap()
    }
}

#[test]
fn ice_floats_steel_sinks_and_oil_stays_on_top() {
    let mut s = Session::new("float");
    s.json("liquid_surface", json!({ "liquid": "eau", "depth": 6 }));
    let ice = s.object("glace", [0.0, 0.5, 0.0], 1.0);
    let steel = s.object("acier", [4.0, 0.5, 0.0], 0.5);
    s.step(3.0);
    let depth = s.components(steel)["Transform3d"]["translation"][1]
        .as_f64()
        .unwrap();
    assert!(depth < -2.0, "l'acier coule : {depth}");
    s.step(40.0);
    let part = s.submerged(ice);
    println!("glace immergée à {part:.2} %");
    assert!((part - 90.0).abs() < 1.5, "{part}");

    let made = s.json(
        "liquid_tank",
        json!({ "position": [0, 10, 0], "size": [0.4, 0.4, 0.4],
                "contents": [ { "liquid": "huile de tournesol", "liters": 16 }, { "liquid": "eau", "liters": 24 } ] }),
    );
    let tank = made["id"].as_u64().unwrap();
    s.step(1.0);
    let state = s.json("liquid_state", json!({ "id": tank }));
    let layers = state["tanks"][0]["layers_bottom_to_top"]
        .as_array()
        .unwrap();
    assert_eq!(layers[0]["liquid"], "water");
    assert!((layers[0]["top"].as_f64().unwrap() - 0.15).abs() < 1e-3);
    assert_eq!(layers[1]["liquid"], "sunflower_oil");
    assert!((layers[1]["top"].as_f64().unwrap() - 0.25).abs() < 1e-3);

    // Un objet tombé dans la cuve y reste, et fait monter le niveau.
    let bolt = s.object("acier", [0.05, 10.3, 0.0], 0.05);
    s.step(5.0);
    let y = s.components(bolt)["Transform3d"]["translation"][1]
        .as_f64()
        .unwrap();
    assert!((9.99..10.08).contains(&y), "au fond de la cuve : {y}");
    let state = s.json("liquid_state", json!({ "id": tank }));
    let top = state["tanks"][0]["layers_bottom_to_top"][1]["top"]
        .as_f64()
        .unwrap();
    assert!(top > 0.2503, "niveau {top}");

    // Tout s'annule en une fois.
    let entities = |s: &mut Session| {
        s.json("query_entities", json!({ "component": "Collider3d" }))["total"].as_u64()
    };
    let before = entities(&mut s);
    s.json("liquid_tank", json!({ "contents": [] }));
    assert_ne!(entities(&mut s), before);
    s.call("undo", json!({})).unwrap();
    assert_eq!(entities(&mut s), before);

    for (args, expected) in [
        (
            json!({ "contents": [{ "liquid": "eau magique", "liters": 1 }] }),
            "eau magique",
        ),
        (
            json!({ "contents": [{ "liquid": "acier", "liters": 1 }] }),
            "Acier",
        ),
        (
            json!({ "contents": [{ "liquid": "eau", "liters": 5000 }] }),
            "1000.0 L",
        ),
        (json!({ "id": bolt }), "LiquidTank"),
        (json!({ "size": [1, 0, 1] }), "size"),
    ] {
        let error = s.call("liquid_tank", args).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn honey_flows_slower_than_water_in_the_ratio_of_their_viscosities() {
    let mut s = Session::new("honey");
    let mut flow = |liquid: &str, x: f32| {
        let made = s.json(
            "liquid_tank",
            json!({ "position": [x, 0, 0], "contents": [{ "liquid": liquid, "liters": 500 }],
                    "outlet": { "diameter": 0.001, "length": 1.0 } }),
        );
        let id = made["id"].as_u64().unwrap();
        s.step(1.0);
        let state = s.json("liquid_state", json!({ "id": id }));
        let liters = state["tanks"][0]["flow"]["liters_per_minute"]
            .as_f64()
            .unwrap();
        let optics = s.json("liquid_optics", json!({ "liquid": liquid }));
        let viscosity = optics["viscosity"].as_f64().unwrap();
        // Même hauteur : la pression suit la densité.
        (liters, viscosity / optics["density"].as_f64().unwrap())
    };
    let (water, water_viscosity) = flow("eau", 0.0);
    let (honey, honey_viscosity) = flow("miel", 5.0);
    let (ratio, expected) = (water / honey, honey_viscosity / water_viscosity);
    println!("débit eau / miel : {ratio:.0}, viscosités : {expected:.0}");
    assert!(
        (ratio / expected - 1.0).abs() < 0.03,
        "{ratio} contre {expected}"
    );
}

#[test]
fn water_reflects_like_fresnel_at_every_angle() {
    let mut s = Session::new("fresnel");
    if !s.gpu() {
        return;
    }
    // Sans lumière ni objet, l'eau ne montre que le reflet du fond uni : le pixel vaut
    // reflet × fond.
    s.create(json!({ "DirectionalLight": { "direction": [0, -1, 0], "intensity": 0.0, "ambient": [0, 0, 0] } }));
    s.measuring();
    s.effect("exposure", json!({ "auto": false, "compensation": 0.0 }));
    s.json(
        "liquid_surface",
        json!({ "liquid": "eau", "size": [4000, 4000], "position": [0, 0, 0] }),
    );
    let background = center(
        &s.shot("fond", json!([0, 10, 0]), json!([0, 40, -50]), [96, 96]),
        5,
    );
    let angles = [0.5_f64, 20.0, 40.0, 53.1, 60.0, 70.0, 80.0, 85.0, 88.0];
    let laws = s.json(
        "liquid_optics",
        json!({ "liquid": "eau", "angles": angles }),
    );
    let mut worst = 0.0_f32;
    for angle in angles {
        let expected = laws["reflectance_by_angle"][format!("{angle}")]
            .as_f64()
            .unwrap() as f32;
        let (sin, cos) = (angle as f32).to_radians().sin_cos();
        // Exposition qui place le bleu du fond reflété vers 0,7 : 8 bits suffisent alors.
        let stops = (0.7 / (background[2] * expected)).log2().min(10.0);
        s.effect("exposure", json!({ "auto": false, "compensation": stops }));
        let eye = json!([0.0, 20.0 * cos, 20.0 * sin]);
        let name = format!("fresnel_{angle}");
        let seen = center(&s.shot(&name, eye, json!([0, 0, 0]), [96, 96]), 1)[2];
        let measured = seen / stops.exp2() / background[2];
        println!("{angle:>5}° : attendu {expected:.5}, mesuré {measured:.5}");
        worst = worst.max((measured / expected - 1.0).abs());
    }
    println!("écart maximal : {:.2} %", worst * 100.0);
    assert!(worst < 0.01, "écart {worst}");
}

#[test]
fn deep_water_is_blue_and_a_glass_of_water_is_clear() {
    let mut s = Session::new("colour");
    if !s.gpu() {
        return;
    }
    s.create(json!({ "Environment": { "time_of_day": 13.0, "season": "summer" } }));
    s.step(0.1);
    // Fond de sable clair en pente : de 0 à 30 m de fond.
    for i in 0..15 {
        let depth = i as f32 * 2.0;
        s.create(json!({
            "Transform3d": { "translation": [-14.0 + 2.0 * i as f32, -depth - 0.5, 0], "scale": [2, 1, 24] },
            "Model3d": { "model": "@cube" }
        }));
    }
    s.json(
        "liquid_surface",
        json!({ "liquid": "eau", "size": [30, 24], "position": [0, -0.02, 0], "depth": 60 }),
    );
    s.object("glace", [4.0, 0.3, 4.0], 2.0);
    s.step(20.0);
    s.shot("bassin", json!([0, 14, 20]), json!([0, -2, 0]), [1200, 700]);
    s.shot(
        "rasant",
        json!([-10, 1.5, 11]),
        json!([6, 0, 0]),
        [1200, 700],
    );
    s.shot(
        "sous_l_eau",
        json!([2, -3, 9]),
        json!([4, 0, 0]),
        [1200, 700],
    );
    s.shot(
        "glacon",
        json!([4, 2.5, 11]),
        json!([4, -0.8, 4]),
        [1200, 700],
    );

    // Mesure : la même eau, sur 4 m, sur 26 m, puis 15 cm sur un sol blanc au soleil.
    s.measuring();
    s.effect("exposure", json!({ "auto": false, "compensation": -1.5 }));
    let mut above = |x: f32| {
        let image = s.shot("fond_vu", json!([x, 8, 0.1]), json!([x, 0, 0]), [96, 96]);
        center(&image, 3)
    };
    let (shallow, deep) = (above(-10.0), above(12.0));
    println!("4 m : {shallow:?} ; 26 m : {deep:?}");
    assert!(shallow[1] > 2.0 * deep[1] && deep[2] > 5.0 * deep[0] && deep[2] > 1.5 * deep[1]);

    s.create(json!({
        "Transform3d": { "translation": [100, -0.05, 0], "scale": [4, 0.1, 4] },
        "Model3d": { "model": "@cube" }
    }));
    let made = s.json(
        "liquid_tank",
        json!({ "position": [100, 0, 0], "size": [1, 0.2, 1], "contents": [], "glass": false }),
    );
    let floor = |s: &mut Session, name: &str| {
        let image = s.shot(name, json!([100, 2, 0.1]), json!([100, 0, 0]), [96, 96]);
        center(&image, 3)
    };
    let empty = floor(&mut s, "verre_vide");
    s.json(
        "liquid_tank",
        json!({ "id": made["id"], "contents": [{ "liquid": "eau", "liters": 150 }] }),
    );
    let full = floor(&mut s, "verre_d_eau");
    let through: Vec<f32> = (0..3).map(|k| full[k] / empty[k]).collect();
    println!("sol vu à travers 15 cm d'eau : {through:?}");
    // La lumière descend puis remonte : 30 cm, qui teintent à peine. Le sol mouillé est plus sombre
    // qu'à sec, car une partie de sa lumière reste sous l'eau : 0,63 à 0,76 dans l'image de référence
    // (`a_floor_under_shallow_water_follows_the_reference`). Sans rayons, le calcul simplifié l'assombrit
    // moins, jusqu'à 0,94.
    assert!(
        through.iter().all(|t| (0.6..0.97).contains(t)) && through[0] > 0.8 * through[2],
        "{through:?}"
    );
}

/// Quinze centimètres d'eau à l'air libre sur un sol blanc : la même teinte en temps réel et dans
/// l'image de référence, que la cuve touche le sol exactement ou à un dixième de millimètre près.
#[test]
fn a_floor_under_shallow_water_follows_the_reference() {
    // Calcul à part, par tirages : colonne d'eau de 1 m sur 1 m sur 15 cm (indice 1,333, 0,31 ; 0,053 et
    // 0,004 d'absorption par mètre), sol mat à 72 %, plein soleil. La luminance est divisée par n² en
    // sortant (0,54 avec les reflets) ; les rebonds sous la surface en rendent la moitié, et le reste
    // s'échappe par les côtés de la colonne.
    const COLUMN: [f32; 3] = [0.68, 0.77, 0.79];
    let mut s = Session::new("shallow");
    if !s.gpu() {
        return;
    }
    if !s.json("get_render_capabilities", json!({}))["path_tracing"]
        .as_bool()
        .unwrap_or(false)
    {
        eprintln!("rendu ignoré : pas de rayons");
        return;
    }
    s.create(json!({ "Environment": { "time_of_day": 13.0, "season": "summer" } }));
    s.step(0.1);
    s.create(json!({
        "Transform3d": { "translation": [100, -0.05, 0], "scale": [4, 0.1, 4] },
        "Model3d": { "model": "@cube" }
    }));
    s.measuring();
    let found = s.json("query_entities", json!({ "with": ["RenderSettings"] }));
    s.json(
        "set_component",
        json!({ "id": found["entities"][0]["id"], "name": "RenderSettings", "value": { "quality": "high" } }),
    );
    s.measuring();
    s.effect("exposure", json!({ "auto": false, "compensation": -1.5 }));
    let made = s.json(
        "liquid_tank",
        json!({ "position": [100, 0, 0], "size": [1, 0.2, 1], "contents": [], "glass": false }),
    );
    let (eye, at) = (json!([100, 2, 0.1]), json!([100, 0, 0]));
    // Une cuve vide, seule dans la scène, se dessine aussi.
    let empty = center(&s.shot("sol_sec", eye.clone(), at.clone(), [96, 96]), 3);
    let water = json!([{ "liquid": "eau", "liters": 150 }]);
    s.json(
        "liquid_tank",
        json!({ "id": made["id"], "contents": water }),
    );
    let share = |seen: [f32; 3]| [0, 1, 2].map(|k| seen[k] / empty[k]);
    let args = json!({
        "width": 96, "height": 96, "eye": eye, "look_at": at, "samples": 256, "bounces": 32
    });
    let traced = (s.call("screenshot_path_traced", args).unwrap().into_iter())
        .find_map(|c| match c {
            ToolContent::Png(bytes) => Some(bytes),
            _ => None,
        })
        .unwrap();
    let traced = share(center(
        &ImageData::from_png_bytes(&traced, "reference").unwrap(),
        8,
    ));
    println!("référence : {traced:?}");
    let near =
        |a: [f32; 3], b: [f32; 3], most: f32| (0..3).all(|k| (a[k] / b[k] - 1.0).abs() < most);
    assert!(near(traced, COLUMN, 0.09), "{traced:?} pour {COLUMN:?}");
    for height in [0.0, 1e-4, -1e-4] {
        s.json(
            "set_component",
            json!({ "id": made["id"], "name": "Transform3d", "value": { "translation": [100, height, 0] } }),
        );
        let seen = share(center(
            &s.shot("sol_mouille", eye.clone(), at.clone(), [96, 96]),
            3,
        ));
        println!("temps réel, cuve à {height} m : {seen:?}");
        assert!(near(seen, traced, 0.1), "{seen:?} pour {traced:?}");
    }
}

#[test]
fn tanks_show_their_liquids() {
    let mut s = Session::new("tanks");
    if !s.gpu() {
        return;
    }
    s.create(json!({ "Environment": { "time_of_day": 11.0, "season": "summer" } }));
    s.step(0.1);
    let table = s.create(json!({
        "Transform3d": { "translation": [0, -0.03, 0], "scale": [3.0, 0.06, 1.2] },
        "Model3d": { "model": "@cube" },
        "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } }
    }));
    s.json("matter_apply", json!({ "id": table, "material": "chêne" }));
    for (i, contents) in [
        json!([{ "liquid": "eau", "liters": 2.5 }]),
        json!([{ "liquid": "eau", "liters": 1.5 }, { "liquid": "huile d'olive", "liters": 1.0 }]),
        json!([{ "liquid": "miel", "liters": 2.5 }]),
        json!([{ "liquid": "lait", "liters": 2.5 }]),
        json!([{ "liquid": "mercure", "liters": 2.5 }]),
        json!([{ "liquid": "sang", "liters": 2.5 }]),
    ]
    .into_iter()
    .enumerate()
    {
        let x = i as f32 * 0.22 - 0.55;
        s.json(
            "liquid_tank",
            json!({ "position": [x, 0.0, 0.0], "size": [0.15, 0.17, 0.15], "contents": contents }),
        );
    }
    s.object("glace", [-0.55, 0.2, 0.0], 0.05);
    s.object("acier", [-0.33, 0.2, 0.0], 0.04);
    s.step(20.0);
    s.shot(
        "cuves",
        json!([0.12, 0.3, 0.8]),
        json!([0, 0.06, 0]),
        [1600, 700],
    );
}

/// Couleur linéaire moyenne d'un petit carré au centre de l'image.
fn center(image: &ImageData, radius: u32) -> [f32; 3] {
    let (w, h) = (image.width(), image.height());
    let mut sum = [0.0; 3];
    for y in h / 2 - radius..h / 2 + radius {
        for x in w / 2 - radius..w / 2 + radius {
            let at = ((y * w + x) * 4) as usize;
            for (k, total) in sum.iter_mut().enumerate() {
                let v = f32::from(image.rgba()[at + k]) / 255.0;
                *total += if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                };
            }
        }
    }
    sum.map(|v| v / (4 * radius * radius) as f32)
}
