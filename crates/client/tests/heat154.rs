//! Critère de la phase 154 rejoué par MCP : barre d'acier contre la solution exacte de
//! l'équation de la chaleur, litre d'eau à 1 kW, feu qui passe d'une table à un rideau mais pas
//! à un mur en béton, eau qui l'éteint ; puis pièce fermée, mousse, fusion, gel, résistance de
//! l'acier, annulation et lumière du métal chaud.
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
        se_heat::install_heat(&mut engine);
        se_destruction::register_destruction_components(&mut engine.registry).unwrap();
        se_destruction::install_physics_with_destruction(
            &mut engine,
            se_physics::Physics3dConfig::default(),
        );
        let root = std::env::temp_dir().join(format!("se-heat154-{name}-{}", std::process::id()));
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
        // L'outil avance de 10 000 ticks au plus.
        let mut left = (seconds * 20.0) as u32;
        while left > 0 {
            let n = left.min(10_000);
            self.call("step", json!({ "n": n })).unwrap();
            left -= n;
        }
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

    fn object(&mut self, material: &str, at: [f32; 3], size: [f32; 3]) -> u64 {
        let id = self.create(json!({
            "Name": material,
            "Transform3d": { "translation": at, "scale": size },
            "Model3d": { "model": "@cube" },
            "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } }
        }));
        self.json("matter_apply", json!({ "id": id, "material": material }));
        id
    }

    fn state(&mut self, id: u64) -> Value {
        self.json("heat_state", json!({ "id": id }))["objects"][0].clone()
    }

    fn burning(&mut self, id: u64) -> bool {
        self.state(id)["burning"] == true
    }
}

/// Solution exacte d'une barre isolée de longueur `l`, un bout tenu à `hot`, l'autre isolé.
fn bar(x: f64, t: f64, l: f64, alpha: f64, cold: f64, hot: f64) -> f64 {
    let sum: f64 = (0..200)
        .map(|n| {
            let k = (f64::from(n) + 0.5) * std::f64::consts::PI / l;
            2.0 / (k * l) * (k * x).sin() * (-alpha * k * k * t).exp()
        })
        .sum();
    hot + (cold - hot) * sum
}

#[test]
fn a_steel_bar_follows_the_heat_equation() {
    let mut s = Session::new("bar");
    let id = s.object("acier", [0.0, 5.0, 0.0], [1.0, 0.02, 0.02]);
    s.json(
        "heat_object",
        json!({ "id": id, "celsius": 500, "face": "-x", "insulated": true }),
    );
    let alpha = se_matter::Library::builtin()
        .unwrap()
        .thermal("steel")
        .unwrap()
        .diffusivity();
    let mut worst = 0.0_f64;
    let mut passed = 0.0;
    for until in [300.0, 1200.0, 3000.0] {
        s.step(until - passed);
        passed = until;
        let state = s.state(id);
        let step = state["along"]["step_m"].as_f64().unwrap();
        for (i, t) in state["along"]["celsius"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            let x = (i as f64 + 0.5) * step;
            let exact = bar(x, f64::from(until), 1.0, alpha, 20.0, 500.0);
            worst = worst.max((t.as_f64().unwrap() / exact - 1.0).abs());
        }
    }
    println!("barre d'acier : écart maximal {:.2} %", worst * 100.0);
    assert!(worst < 0.05, "{worst}");
}

#[test]
fn a_liter_of_water_boils_on_time_and_freezes() {
    let mut s = Session::new("water");
    let made = s.json(
        "liquid_tank",
        json!({ "size": [0.1, 0.12, 0.1], "contents": [{ "liquid": "eau", "liters": 1 }] }),
    );
    let tank = made["id"].as_u64().unwrap();
    s.json(
        "heat_object",
        json!({ "id": tank, "watts": 1000, "insulated": true }),
    );
    let mut seconds = 0.0_f64;
    while s.state(tank)["celsius"].as_f64().unwrap_or(20.0) < 99.8 {
        s.step(1.0);
        seconds += 1.0;
        assert!(seconds < 600.0);
    }
    let expected = 0.998 * 4184.0 * 80.0 / 1000.0;
    println!("un litre d'eau : {seconds} s, calcul {expected:.0} s");
    assert!((seconds / expected - 1.0).abs() < 0.05);

    // Le même litre refroidi à 1 kW : 4 kJ jusqu'à 0 °C puis 333 kJ pour geler.
    s.json("heat_object", json!({ "id": tank, "start_celsius": 1.0 }));
    s.json(
        "heat_object",
        json!({ "id": tank, "watts": -1000, "insulated": true }),
    );
    let mut seconds = 0.0_f64;
    while s.state(tank)["frozen"].as_f64().unwrap_or(0.0) < 0.99 {
        s.step(1.0);
        seconds += 1.0;
        assert!(seconds < 600.0, "{}", s.state(tank));
    }
    println!("le geler : {seconds} s, calcul 336 s");
    assert!((seconds / 336.0 - 1.0).abs() < 0.05);
}

#[test]
fn fire_spreads_from_the_table_to_the_curtain_then_water_stops_it() {
    let mut s = Session::new("fire");
    let gpu = s.gpu();
    s.create(json!({ "DirectionalLight": { "direction": [-0.4, -1, -0.6], "intensity": 1.2, "ambient": [0.12, 0.12, 0.14] } }));
    s.create(json!({
        "Transform3d": { "translation": [0, -0.05, 0], "scale": [8, 0.1, 8] },
        "Model3d": { "model": "@cube" }
    }));
    let table = s.object("wood_oak_white_white", [0.0, 0.75, 0.0], [1.2, 0.03, 0.8]);
    let curtain = s.object("cotton_curtain", [0.7, 1.3, 0.0], [0.002, 2.2, 1.4]);
    let wall = s.object("béton", [-0.8, 1.25, 0.0], [0.2, 2.5, 3.0]);
    let view = |s: &mut Session, name: &str| {
        if gpu {
            s.shot(
                name,
                json!([2.4, 1.9, 4.4]),
                json!([0, 1.2, 0]),
                [1000, 640],
            );
        }
    };
    view(&mut s, "feu_0_avant");
    s.json("heat_object", json!({ "id": table, "ignite": true }));
    let mut seconds = 0;
    while !s.burning(curtain) {
        s.step(5.0);
        seconds += 5;
        assert!(!s.burning(wall) && seconds < 900, "{seconds} s");
    }
    println!(
        "le rideau prend feu après {seconds} s, la table donne {} kW",
        s.state(table)["power_kw"]
    );
    view(&mut s, "feu_1_rideau");
    // Ce que subirait quelqu'un debout à côté.
    let near = s.json("heat_at", json!({ "position": [0.0, 1.5, 0.9] }));
    let far = s.json("heat_at", json!({ "position": [0.0, 1.5, 30.0] }));
    let kw = |v: &Value| v["radiation_kw_per_m2"].as_f64().unwrap();
    assert!(kw(&near) > 5.0 && kw(&far) < 0.5, "{near} {far}");
    assert_eq!(far["danger"], "aucun");

    s.step(30.0);
    s.json(
        "heat_spray",
        json!({ "target": table, "liters": 40, "liters_per_minute": 60 }),
    );
    s.step(60.0);
    let state = s.state(table);
    assert!(state["burning"] == false, "{state}");
    assert!(state["fuel_left"].as_f64().unwrap() > 0.5, "{state}");
    assert!(state["charred"].as_f64().unwrap() > 0.1, "{state}");
    println!("table : {state}\nrideau : {}", s.state(curtain));
    view(&mut s, "feu_2_eteint");
    s.step(300.0);
    assert!(!s.burning(table) && !s.burning(wall));
}

#[test]
fn a_closed_room_smothers_the_fire_and_undo_removes_it() {
    let mut s = Session::new("room");
    let peak = |s: &mut Session, open: bool| {
        let room = s.json(
            "heat_room",
            json!({ "position": [0, 0, 0], "size": [3, 2.4, 3], "open": open }),
        )["id"]
            .as_u64()
            .unwrap();
        let table = s.object("wood_oak_white_white", [0.0, 0.75, 0.0], [1.6, 0.03, 1.2]);
        s.json("heat_object", json!({ "id": table, "ignite": true }));
        s.step(1500.0);
        let air = s.json("heat_state", json!({ "id": room }))["rooms"][0].clone();
        let table_state = s.state(table);
        println!("ouverte {open} : {air}\n{table_state}");
        for id in [room, table] {
            s.json("delete_entity", json!({ "id": id, "confirm": true }));
        }
        (air, table_state)
    };
    let (_, open) = peak(&mut s, true);
    let (closed_air, closed) = peak(&mut s, false);
    assert_eq!(closed["burning"], false);
    assert!(closed["celsius"].as_f64().unwrap() > 19.0, "{closed}");
    assert!(closed_air["oxygen_percent"].as_f64().unwrap() < 17.0);
    assert!(closed["fuel_left"].as_f64() > open["fuel_left"].as_f64());

    // Annuler l'allumage efface le feu et ses dégâts.
    let table = s.object("wood_oak_white_white", [9.0, 0.75, 0.0], [1.2, 0.03, 0.8]);
    let before = s.components(table);
    s.json("heat_object", json!({ "id": table, "ignite": true }));
    s.step(120.0);
    assert!(s.burning(table));
    s.call("undo", json!({})).unwrap();
    s.step(1.0);
    assert_eq!(s.components(table), before);
}

#[test]
fn foam_not_water_stops_burning_gasoline() {
    let mut s = Session::new("gasoline");
    let made = s.json(
        "liquid_tank",
        json!({ "size": [1, 0.3, 1], "contents": [{ "liquid": "essence", "liters": 100 }] }),
    );
    let tank = made["id"].as_u64().unwrap();
    s.json("heat_object", json!({ "id": tank, "ignite": true }));
    s.step(30.0);
    let state = s.state(tank);
    println!("essence : {state}");
    let power = state["power_kw"].as_f64().unwrap();
    assert!((800.0..3500.0).contains(&power), "{state}");
    let spray = |s: &mut Session, agent: &str| {
        s.json(
            "heat_spray",
            json!({ "target": tank, "agent": agent, "liters": 30, "liters_per_minute": 60 }),
        );
        s.step(40.0);
    };
    spray(&mut s, "water");
    assert!(s.burning(tank));
    spray(&mut s, "foam");
    assert!(!s.burning(tank), "{}", s.state(tank));
}

#[test]
fn hot_steel_weakens_and_ice_melts() {
    let mut s = Session::new("steel");
    let beam = s.object("acier", [0.0, 3.0, 0.0], [2.0, 0.1, 0.1]);
    let strength = |s: &mut Session, celsius: f64| {
        s.json(
            "heat_object",
            json!({ "id": beam, "celsius": celsius, "start_celsius": celsius }),
        );
        s.step(5.0);
        s.state(beam)["strength"].as_f64().unwrap()
    };
    let (warm, hot) = (strength(&mut s, 200.0), strength(&mut s, 700.0));
    println!("résistance de l'acier : {warm} à 200 °C, {hot} à 700 °C");
    // Eurocode 3 : intacte jusqu'à 400 °C, 23 % à 700 °C.
    assert!(warm > 0.99 && (hot - 0.23).abs() < 0.04);

    let ice = s.object("glace", [5.0, 0.5, 0.0], [0.1, 0.1, 0.1]);
    s.json("heat_object", json!({ "id": ice, "start_celsius": -5 }));
    s.json(
        "heat_object",
        json!({ "id": ice, "watts": 500, "insulated": true }),
    );
    s.step(300.0);
    let state = s.state(ice);
    // 917 g : 9,6 kJ jusqu'à 0 °C puis 306 kJ ; il en a reçu 150.
    let melted = state["melted"].as_f64().unwrap();
    println!("glaçon : {state}");
    assert!((melted - (150.0 - 9.6) / 306.0).abs() < 0.03, "{state}");

    for (args, expected) in [
        (json!({ "id": 9999, "ignite": true }), "9999"),
        (json!({ "id": beam, "ignite": true }), "brûle"),
        (json!({ "id": beam, "watts": 10, "celsius": 20 }), "watts"),
    ] {
        let error = s.call("heat_object", args.clone()).err();
        println!("{args} : {error:?}");
        assert!(error.is_some_and(|e| e.contains(expected)), "{args}");
    }
}

#[test]
fn a_burning_shelf_gives_way_under_its_load() {
    let mut s = Session::new("shelf");
    let shelf = s.object("wood_oak_white_white", [0.0, 2.0, 0.0], [1.2, 0.03, 0.4]);
    s.json(
        "destruction_object",
        json!({ "id": shelf, "anchors": "edges" }),
    );
    let load = |s: &mut Session| {
        s.json("destruction_state", json!({ "id": shelf }))["breakable"][0]["resistance"]
            ["load_at_center_kg"]
            .as_f64()
    };
    let cold = load(&mut s).unwrap();
    // Un bloc d'acier du tiers de ce qu'elle porte à froid.
    let side = (cold / 3.0 / 7850.0).cbrt() as f32;
    let weight = s.object("acier", [0.0, 2.016 + side / 2.0, 0.0], [side; 3]);
    s.json(
        "set_component",
        json!({ "id": weight, "name": "RigidBody3d", "value": { "kind": "dynamic" } }),
    );
    s.step(20.0);
    assert!(load(&mut s).is_some(), "elle porte sa charge à froid");
    s.json("heat_object", json!({ "id": shelf, "ignite": true }));
    let (mut seconds, mut left) = (0, cold);
    while let Some(now) = load(&mut s) {
        left = now;
        s.step(5.0);
        seconds += 5;
        assert!(seconds < 2400, "{now} kg sur {cold} : {}", s.state(shelf));
    }
    let state = s.state(shelf);
    println!("porte {cold:.0} kg, puis {left:.0} ; cède après {seconds} s : {state}");
    assert!(left < 0.6 * cold);
    s.step(3.0);
    let y = s.components(weight)["Transform3d"]["translation"][1]
        .as_f64()
        .unwrap();
    assert!(y < 1.9, "la charge est restée en l'air : {y}");
    // Ses débris gardent leur chaleur et leur combustible.
    let after = s.state(shelf);
    assert!(after["celsius"].as_f64().unwrap() > 60.0, "{after}");
}

#[test]
fn hot_metal_glows_like_a_black_body() {
    // L'ajustement du rendu contre la loi de Planck intégrée.
    for kelvin in [900.0, 1100.0, 1300.0, 1600.0, 2000.0, 2600.0, 3300.0] {
        let (color, nits) = se_matter::blackbody(kelvin);
        let seen = se_render::heat_glow(kelvin as f32);
        let scale = 0.85 * nits as f32 / se_render::NITS_PER_UNIT;
        if color[0] * scale < 390.0 {
            assert!(
                (seen[0] / (color[0] * scale) - 1.0).abs() < 0.03,
                "{kelvin}"
            );
        }
        for k in [1, 2] {
            let gap = seen[k] / seen[0] - color[k] / color[0];
            assert!(gap.abs() < 0.01, "{kelvin} K : {seen:?} contre {color:?}");
        }
    }
    let mut s = Session::new("glow");
    if !s.gpu() {
        return;
    }
    // Barre chauffée à un bout, dans la pénombre.
    s.create(json!({ "Environment": { "time_of_day": 21.0, "season": "summer" } }));
    s.create(json!({
        "Transform3d": { "translation": [0, -0.05, 0], "scale": [6, 0.1, 6] },
        "Model3d": { "model": "@cube" }
    }));
    let bar = s.object("acier", [0.0, 0.5, 0.0], [1.0, 0.08, 0.08]);
    s.json(
        "heat_object",
        json!({ "id": bar, "celsius": 1250, "face": "-x" }),
    );
    s.step(1500.0);
    println!("{}", s.state(bar)["along"]);
    s.shot(
        "barre_rouge",
        json!([-0.1, 0.8, 1.2]),
        json!([0, 0.45, 0]),
        [1000, 560],
    );

    // Mesure, sans autre lumière : le pixel vaut l'émission. L'acier reflète ce qui l'entoure,
    // fond de l'image compris : il est enfermé dans une boîte noire.
    let mut s = Session::new("glow-measure");
    assert!(s.gpu());
    s.create(json!({ "DirectionalLight": { "direction": [0, -1, 0], "intensity": 0.0, "ambient": [0, 0, 0] } }));
    s.measuring();
    for axis in 0..3 {
        for side in [-5.0, 5.0] {
            let (mut at, mut size) = ([0.0; 3], [10.0; 3]);
            (at[axis], size[axis]) = (side, 0.2);
            s.create(json!({
                "Transform3d": { "translation": at, "scale": size },
                "Model3d": { "model": "@cube" },
                "Material3d": { "base_color": [0, 0, 0, 1], "roughness": 1.0 }
            }));
        }
    }
    let cube = s.object("acier", [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    // Une carte graphique récente prend « high » d'elle-même, un rendu sans carte « low ».
    for (quality, celsius) in ["low", "medium", "high"]
        .into_iter()
        .flat_map(|q| [900.0_f64, 1100.0, 1300.0].map(|c| (q, c)))
    {
        s.json(
            "set_render_quality",
            json!({ "quality": quality, "keep_overrides": true }),
        );
        s.json(
            "heat_object",
            json!({ "id": cube, "celsius": celsius, "start_celsius": celsius }),
        );
        s.step(0.5);
        let law = s.json("heat_glow", json!({ "celsius": celsius }));
        let light = se_render::heat_glow(celsius as f32 + 273.15);
        let stops = (0.6 / light[0]).log2();
        s.effect("exposure", json!({ "auto": false, "compensation": stops }));
        let image = s.shot("acier_chaud", json!([0, 0, 3]), json!([0, 0, 0]), [96, 96]);
        let seen = center(&image, 5);
        let green = law["color"][1].as_f64().unwrap() as f32;
        println!("{quality}, {celsius} °C : {seen:?}, vert attendu {green:.3} du rouge");
        assert!((seen[0] / 0.6 - 1.0).abs() < 0.05, "{quality} : {seen:?}");
        assert!(
            (seen[1] / seen[0] - green).abs() < 0.03,
            "{quality} : {seen:?}"
        );
    }
}

/// Lumière moyenne (0 à 1, linéaire) au centre de l'image.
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
