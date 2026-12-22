//! Critère de la phase 156 rejoué uniquement par MCP, avec les réglages par défaut : réservoir
//! chauffé, vérin de 5 cm à 6 bars, deux pièces reliées, ballon d'hélium ou d'air, explosion.
//! Les captures demandent un GPU ; sans GPU : ignorées, sauf si `SE_REQUIRE_GPU=1`.
//! `SE_SHOT_DIR=dossier` les enregistre.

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
        se_liquid::install_liquids(&mut engine);
        se_gas::install_gas(&mut engine);
        se_wind::install_wind(&mut engine);
        se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
        let root = std::env::temp_dir().join(format!("se-gaz156-{name}-{}", std::process::id()));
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
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
            .into_iter()
            .find_map(|c| match c {
                ToolContent::Json(v) => Some(v),
                ToolContent::Text(t) => serde_json::from_str(&t).ok(),
                ToolContent::Png(_) => None,
            })
            .unwrap()
    }

    fn step(&mut self, ticks: u32) {
        self.call("step", json!({ "n": ticks })).unwrap();
    }

    fn place(&mut self, id: u64) -> [f64; 3] {
        let world = &mut self.engine.world;
        let entity = se_command::entity_by_id(world, se_command::EntityId(id)).unwrap();
        let t = world.get::<se_ecs::Transform3d>(entity).unwrap();
        t.translation.to_array().map(f64::from)
    }

    fn shot(&mut self, name: &str, eye: [f32; 3], look_at: [f32; 3]) -> ImageData {
        let args = json!({ "width": 960, "height": 540, "eye": eye, "look_at": look_at });
        let png = self
            .call("screenshot", args)
            .unwrap()
            .into_iter()
            .find_map(|c| match c {
                ToolContent::Png(bytes) => Some(bytes),
                _ => None,
            })
            .unwrap();
        if let Ok(dir) = std::env::var("SE_SHOT_DIR")
            && !name.is_empty()
        {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), &png).unwrap();
        }
        ImageData::from_png_bytes(&png, name).unwrap()
    }

    fn id(&mut self, tool: &str, args: Value) -> u64 {
        self.json(tool, args)["id"].as_u64().unwrap()
    }

    fn volume(&mut self, id: u64) -> Value {
        self.json("gas_state", json!({ "id": id }))["volumes"][0].clone()
    }

    fn undo(&mut self) {
        self.call("undo", json!({})).unwrap();
    }
}

fn number(value: &Value, key: &str) -> f64 {
    value[key]
        .as_f64()
        .unwrap_or_else(|| panic!("« {key} » absent de {value}"))
}

#[test]
fn the_criterion_replays_through_mcp() {
    let mut s = Session::new("critere");
    s.call("set_wind", json!({ "speed": 0 })).unwrap();

    // Un réservoir chauffé suit la formule à 2 % près.
    let tank = s.id(
        "gas_volume",
        json!({ "kind": "tank", "position": [20, 1, 0], "heating": 2000, "insulated": true }),
    );
    let cold = s.volume(tank);
    assert!((number(&cold, "pressure_bars") - 8.0).abs() < 1e-3);
    s.step(600);
    let hot = s.volume(tank);
    let kelvin = |v: &Value| number(v, "temperature_celsius") + 273.15;
    let formula = number(&cold, "absolute_bars") * kelvin(&hot) / kelvin(&cold);
    assert!(kelvin(&hot) - kelvin(&cold) > 40.0);
    assert!(
        (number(&hot, "absolute_bars") / formula - 1.0).abs() < 0.02,
        "{hot}"
    );

    // Un vérin de 5 cm à 6 bars pousse avec environ 1 180 N.
    let piston = s.id(
        "gas_piston",
        json!({ "position": [10, 0, 0], "diameter": 0.05, "pressure": 6 }),
    );
    let low = s.place(piston)[1];
    s.step(20);
    let state = s.json("gas_state", json!({ "id": piston }));
    let force = number(&state["pistons"][0], "force_newtons");
    assert!((force - 1180.0).abs() < 12.0, "{force}");
    assert!((s.place(piston)[1] - low - 0.3).abs() < 0.01);
    s.json("gas_piston", json!({ "id": piston, "drive": -1 }));
    s.step(20);
    assert!((s.place(piston)[1] - low).abs() < 0.01);

    // Deux pièces reliées s'équilibrent sans perte de gaz.
    let a = s.id(
        "gas_volume",
        json!({ "position": [0, 1.25, 20], "pressure": 0.3 }),
    );
    let b = s.id("gas_volume", json!({ "position": [5, 1.25, 20] }));
    let total = number(&s.volume(a), "kg") + number(&s.volume(b), "kg");
    let door = s.id("gas_link", json!({ "from": a, "to": b, "diameter": 0.1 }));
    s.step(20);
    let flow = s.json("gas_state", json!({ "id": door }));
    assert!(
        number(&flow["openings"][0], "grams_per_second") > 100.0,
        "{flow}"
    );
    s.step(1200);
    let (a, b) = (s.volume(a), s.volume(b));
    assert!((number(&a, "absolute_bars") - number(&b, "absolute_bars")).abs() < 1e-3);
    let left = number(&a, "kg") + number(&b, "kg");
    assert!((left / total - 1.0).abs() < 1e-3, "{left} {total}");

    // Un ballon d'hélium monte ; le même rempli d'air ne monte pas.
    let helium = s.id(
        "gas_volume",
        json!({ "kind": "balloon", "position": [0, 5, 0] }),
    );
    let air = s.id(
        "gas_volume",
        json!({ "kind": "balloon", "gas": "air", "position": [2, 5, 0] }),
    );
    s.step(40);
    assert!(s.place(helium)[1] > 6.5 && s.place(air)[1] < 5.0);
}

#[test]
fn an_explosion_is_measured_and_can_be_undone() {
    let mut s = Session::new("explosion");
    s.call("set_wind", json!({ "speed": 0 })).unwrap();
    // Fuite de méthane dans une pièce : trop peu, puis l'étincelle part.
    let room = s.id(
        "gas_volume",
        json!({ "position": [0, 1.25, 0], "shell": { "material": "glass", "thickness_mm": 6 },
            "mix": [{ "gas": "air", "share": 97 }, { "gas": "méthane", "share": 3 }] }),
    );
    let error = s.call("gas_ignite", json!({ "id": room })).unwrap_err();
    assert!(error.contains("il en faut au moins"), "{error}");
    s.json("gas_volume", json!({ "id": room, "gas": "air" }));
    s.json(
        "gas_volume",
        json!({ "id": room, "add": [{ "gas": "méthane", "mass": 1.9 }], "breakable": false }),
    );
    s.undo();
    let mixed = json!([{ "gas": "air", "share": 92 }, { "gas": "méthane", "share": 8 }]);
    let ready = s.json("gas_volume", json!({ "id": room, "mix": mixed }));
    assert_eq!(ready["volume"]["flammable"]["explosive"], true, "{ready}");
    s.json("gas_ignite", json!({ "id": room }));
    s.step(60);
    let state = s.json("gas_state", json!({ "id": room }));
    assert_eq!(state["volumes"][0]["burst"], true);
    assert_eq!(state["blasts"][0]["kind"], "explosion");

    // Une charge : l'objet proche reçoit plus que le lointain, et celui derrière le mur moins.
    let near = s.id(
        "gas_volume",
        json!({ "kind": "balloon", "position": [35, 1, 0] }),
    );
    let far = s.id(
        "gas_volume",
        json!({ "kind": "balloon", "position": [30, 1, 10] }),
    );
    let hidden = s.id(
        "gas_volume",
        json!({ "kind": "balloon", "position": [25, 1, 0] }),
    );
    s.json(
        "create_entity",
        json!({ "components": {
            "Transform3d": { "translation": [27, 1, 0] },
            "Collider3d": { "shape": { "box": { "half_extents": [0.2, 2, 3] } } }
        } }),
    );
    s.step(1);
    let bomb = s.id("gas_blast", json!({ "position": [30, 1, 0], "tnt": 1 }));
    s.step(4);
    let blast = s.json("gas_state", json!({ "id": bomb }))["blasts"][0].clone();
    let shock = |id: u64| {
        let hits = blast["hits"].as_array().unwrap();
        let hit = hits.iter().find(|h| h["id"] == id);
        number(
            hit.unwrap_or_else(|| panic!("{id} : {blast}")),
            "overpressure_kpa",
        )
    };
    assert!(
        shock(near) > 2.0 * shock(far) && shock(near) > 2.0 * shock(hidden),
        "{blast}"
    );

    let deep = s.json("gas_state", json!({ "point": [0, 5500, 0] }));
    assert!(
        (number(&deep, "absolute_bars") - 0.505).abs() < 0.01,
        "{deep}"
    );
}

#[test]
fn the_bottle_the_balloon_and_the_blast_are_visible() {
    let mut s = Session::new("captures");
    s.capturer = Some(Capturer::new(s.root.clone(), TextureFilter::Nearest));
    if let Err(e) = s.call("screenshot", json!({ "width": 960, "height": 540 })) {
        assert!(std::env::var("SE_REQUIRE_GPU").is_err(), "GPU exigé : {e}");
        eprintln!("test ignoré : {e}");
        return;
    }
    s.call("set_wind", json!({ "speed": 0 })).unwrap();
    s.json(
        "create_entity",
        json!({ "components": {
            "Transform3d": { "translation": [0, -0.1, 0], "scale": [40, 0.2, 40] },
            "Model3d": { "model": "@cube", "tint": [0.5, 0.5, 0.5, 1] },
            "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } }
        } }),
    );
    s.json(
        "create_entity",
        json!({ "components": {
            "Transform3d": { "translation": [0, 8, 0], "rotation": [-50, 35, 0] },
            "DirectionalLight": { "intensity": 3 }
        } }),
    );
    s.id(
        "gas_volume",
        json!({ "kind": "tank", "position": [-1.5, 0.6, 0] }),
    );
    let balloon = s.id(
        "gas_volume",
        json!({ "kind": "balloon", "position": [0, 0.8, 0] }),
    );
    s.id(
        "gas_piston",
        json!({ "position": [1.5, 0, 0], "diameter": 0.2, "stroke": 0.6 }),
    );
    let (eye, target) = ([0.0, 1.4, 5.0], [0.0, 1.0, 0.0]);
    let before = s.shot("gaz_avant", eye, target);
    s.step(12);
    assert!(s.place(balloon)[1] > 1.2);
    let after = s.shot("gaz_apres", eye, target);
    assert!(difference(&before, &after) > 0.001);
    s.id("gas_blast", json!({ "position": [0, 1, -6], "tnt": 5 }));
    s.step(6);
    let fire = s.shot("gaz_explosion", [0.0, 3.0, 14.0], [0.0, 2.0, -6.0]);
    let bright = fire
        .rgba()
        .chunks(4)
        .filter(|p| p[0] > 200 && p[2] < p[0].saturating_sub(40))
        .count();
    assert!(bright > 200, "{bright} pixels de flamme");
}

/// Part des pixels qui changent nettement.
fn difference(a: &ImageData, b: &ImageData) -> f64 {
    let changed = a
        .rgba()
        .chunks(4)
        .zip(b.rgba().chunks(4))
        .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 24))
        .count();
    changed as f64 / (a.rgba().len() / 4) as f64
}
