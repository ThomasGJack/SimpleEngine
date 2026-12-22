//! Phase 166 : une IA crée un véhicule de chaque famille d'une phrase, le vérifie au banc
//! d'essai, change ses pièces, le casse, le répare et ouvre d'anciens fichiers, uniquement
//! par les outils MCP.
//!
//! `SE_SHOT_DIR=dossier` enregistre la capture des familles côte à côte.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::{ImageData, OffscreenRenderer, TextureFilter};
use serde_json::{Value, json};

struct Rig {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    root: PathBuf,
    assets: PathBuf,
    capturer: Capturer,
    png: Option<Vec<u8>>,
}

impl Rig {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("se_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let assets = root.join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        se_vehicle::install(&mut engine).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(assets.clone(), TextureFilter::Linear),
            root,
            assets,
            png: None,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let size = client::game_ui::ui_size((1280, 720));
        let assets = self.assets.clone();
        // Ce que fait la boucle du client avant chaque appel.
        for line in client::race_view::headless_ui(
            &mut self.engine.world,
            &self.engine.registry,
            &assets,
            size,
        ) {
            assert!(line.starts_with("UI en jeu"), "{line}");
        }
        let (request, mut rx) = McpRequest::new("test", tool, args);
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, r: &se_mcp::ScreenshotRequest| capturer.capture(engine, r);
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
        let content = rx.try_recv().unwrap()?;
        let mut out = Value::Null;
        for c in content {
            match c {
                ToolContent::Text(t) => {
                    out = serde_json::from_str(&t).unwrap_or(Value::String(t));
                }
                ToolContent::Json(v) => out = v,
                ToolContent::Png(p) => self.png = Some(p),
            }
        }
        client::race_view::headless_ui(
            &mut self.engine.world,
            &self.engine.registry,
            &assets,
            size,
        );
        Ok(out)
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"))
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("nombre attendu : {v}"))
}

/// Une phrase par famille : ce que dirait un débutant.
const WISHES: [(&str, &str, &str); 8] = [
    ("berline", "car", "fais une berline de 1 500 kg à traction"),
    ("camion", "car", "un camion de 12 tonnes"),
    ("moto", "moto", "une moto de 200 kg"),
    ("canot", "boat", "un bateau de 6 m avec 150 chevaux"),
    ("avion", "plane", "un petit avion de 1 100 kg"),
    ("helico", "helicopter", "un hélicoptère de 1,5 tonne"),
    ("plongeur", "submarine", "un sous-marin"),
    ("navette", "spaceship", "un vaisseau spatial"),
];

#[test]
fn one_vehicle_of_every_family_from_a_sentence() {
    let mut rig = Rig::new("atelier_familles");
    let can_draw = OffscreenRenderer::new(16, 16).is_ok();
    assert!(
        can_draw || std::env::var("SE_REQUIRE_GPU").is_err(),
        "pas de GPU"
    );
    rig.ok(
        "create_entity",
        json!({ "components": { "Name": "Soleil", "Transform3d": { "translation": [0, 10, 0], "rotation": [-50, 35, 0] },
                "DirectionalLight": { "intensity": 3.0 } } }),
    );
    let mut x = 0.0;
    for (name, family, text) in WISHES {
        let made = rig.ok(
            "vehicle_design",
            json!({ "name": name, "text": text, "position": [x, 0, 0], "yaw": 25 }),
        );
        assert_eq!(made["family"], family, "{made}");
        assert_eq!(made["bench_passed"], true, "{text}\n{}", made["bench"]);
        assert!(num(&made["id"]) > 0.0, "{made}");
        assert!(rig.assets.join(made["type"].as_str().unwrap()).exists());
        assert!(rig.assets.join(made["model"].as_str().unwrap()).exists());
        // Le fichier se rouvre et redonne le même banc.
        let again = rig.ok("vehicle_bench", json!({ "type": made["type"] }));
        assert_eq!(again["passed"], true, "{}", again["lines"]);
        assert_eq!(again["lines"], made["bench"], "{text}");
        assert!(!again["curves"].as_array().unwrap().is_empty());
        x += 9.0;
    }
    if !can_draw {
        return;
    }
    rig.ok(
        "screenshot",
        json!({ "eye": [31, 14, -44], "look_at": [31, 1, 0], "width": 1280, "height": 560 }),
    );
    let png = rig.png.take().unwrap();
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(PathBuf::from(dir).join("atelier.png"), &png).unwrap();
    }
    let image = ImageData::from_png_bytes(&png, "atelier").unwrap();
    let colours: std::collections::HashSet<_> = image
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| (p[0] / 32, p[1] / 32, p[2] / 32))
        .collect();
    assert!(colours.len() > 12, "{} couleurs", colours.len());
}

#[test]
fn parts_change_break_and_get_repaired() {
    let mut rig = Rig::new("atelier_pieces");
    let kinds = rig.ok("vehicle_catalog", json!({}));
    assert!(kinds["parts"].as_array().unwrap().len() >= 14, "{kinds}");
    assert!(kinds["examples"].as_array().unwrap().len() >= 14);
    let made = rig.ok(
        "vehicle_design",
        json!({ "name": "essai", "example": "berline", "position": [0, 0, 0],
                "parts": { "coffre": { "kind": "load", "position": [0, 0.3, 1.5], "size": [1, 0.4, 0.6], "mass": 80 } } }),
    );
    let id = made["id"].clone();
    let mass = num(&made["masses"]["mass_kg"]);
    let center = num(&made["masses"]["center_of_gravity"][2]);

    // Retirer le coffre allège l'arrière, un moteur plus fort va plus vite.
    let lighter = rig.ok(
        "vehicle_part",
        json!({ "id": id, "part": "coffre", "remove": true }),
    );
    assert!((mass - num(&lighter["masses"]["mass_kg"]) - 80.0).abs() < 0.1);
    assert!(num(&lighter["masses"]["center_of_gravity"][2]) < center);
    let engine = rig.ok("vehicle_catalog", json!({ "id": id }))["parts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["kind"] == "engine")
        .unwrap()["name"]
        .clone();
    let before = rig.ok("vehicle_bench", json!({ "id": id }));
    rig.ok(
        "vehicle_part",
        json!({ "id": id, "part": engine, "set": { "power_kw": 300 } }),
    );
    let after = rig.ok("vehicle_bench", json!({ "id": id }));
    let measure = |v: &Value| num(&v["checks"][0]["measured"]);
    assert!(
        measure(&after) < 0.8 * measure(&before),
        "{} puis {}",
        before["lines"],
        after["lines"]
    );
    // Erreurs qui montrent les choix.
    for (args, part) in [
        (
            json!({ "id": id, "part": engine, "set": { "turbo": 1 } }),
            "power_kw",
        ),
        (
            json!({ "id": id, "part": "voile", "set": { "power_kw": 1 } }),
            "kind",
        ),
        (json!({ "id": 99, "part": "voile", "remove": true }), "99"),
    ] {
        let err = rig.call("vehicle_part", args).unwrap_err();
        assert!(err.contains(part), "{err}");
    }
    let err = rig
        .call(
            "vehicle_design",
            json!({ "name": "essai", "example": "moto" }),
        )
        .unwrap_err();
    assert!(err.contains("confirm"), "{err}");
    let err = rig
        .call("vehicle_design", json!({ "name": "rien" }))
        .unwrap_err();
    assert!(err.contains("text"), "{err}");

    // Un camion l'emboutit : des pièces cassent, on répare, on annule, on refait.
    rig.ok("undo", json!({}));
    let truck = rig.ok(
        "vehicle_design",
        json!({ "name": "belier", "example": "camion", "position": [0, 0, 45] }),
    );
    rig.ok("vehicle_drive", json!({ "id": truck["id"], "throttle": 1 }));
    rig.ok("step", json!({ "n": 240 }));
    let hit = rig.ok("vehicle_status", json!({ "id": id }));
    let worst = |v: &Value| {
        v["parts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| num(&p["state_percent"]))
            .fold(100.0, f64::min)
    };
    assert!(worst(&hit) < 90.0, "{}", hit["parts"]);
    let fixed = rig.ok("vehicle_repair", json!({ "id": id }));
    assert_eq!(worst(&fixed), 100.0, "{fixed}");
    rig.ok("undo", json!({}));
    let old = rig.ok("vehicle_status", json!({ "id": id }));
    assert_eq!(old["parts"], hit["parts"]);
    let one = hit["parts"]
        .as_array()
        .unwrap()
        .iter()
        .min_by(|a, b| num(&a["state_percent"]).total_cmp(&num(&b["state_percent"])))
        .unwrap()["part"]
        .as_str()
        .unwrap()
        .split(" (")
        .next()
        .unwrap()
        .to_owned();
    let done = rig.ok("vehicle_repair", json!({ "id": id, "part": one }));
    assert!(!done["repaired"].as_array().unwrap().is_empty(), "{done}");
    let err = rig
        .call("vehicle_repair", json!({ "id": id, "part": "voile" }))
        .unwrap_err();
    assert!(err.contains(&one), "{err}");
}

#[test]
fn old_vehicle_files_open_and_become_parts() {
    let mut rig = Rig::new("atelier_anciens");
    std::fs::create_dir_all(rig.assets.join("vehicles")).unwrap();
    // Un fichier écrit avant l'atelier (version 1).
    std::fs::write(
        rig.assets.join("vehicles/ancien.sevehicle"),
        "version = 1\nname = \"ancien\"\n\n[params.car]\nmax_speed = 50.0\n",
    )
    .unwrap();
    let old = rig.ok(
        "vehicle_spawn",
        json!({ "type": "vehicles/ancien.sevehicle", "position": [0, 0, 0] }),
    );
    let err = rig
        .call(
            "vehicle_part",
            json!({ "id": old["id"], "part": "moteur", "remove": true }),
        )
        .unwrap_err();
    assert!(err.contains("vehicle_convert"), "{err}");
    let new = rig.ok("vehicle_convert", json!({ "id": old["id"] }));
    assert!(
        (num(&new["masses"]["top_speed_kmh"]) - 180.0).abs() < 20.0,
        "{new}"
    );
    let bench = rig.ok("vehicle_bench", json!({ "id": old["id"] }));
    assert_eq!(bench["passed"], true, "{}", bench["lines"]);
    let file = rig.ok(
        "vehicle_convert",
        json!({ "type": "vehicles/ancien.sevehicle", "name": "nouveau" }),
    );
    let text = std::fs::read_to_string(rig.assets.join(file["type"].as_str().unwrap())).unwrap();
    assert!(text.contains("version = 2") && text.contains("[[params.built.parts]]"));
}

/// Phase 169 : planeur, ballon, parachute, avion et hélicoptère, créés, pilotés et mesurés
/// sans une ligne de code.
#[test]
fn an_ai_flies_every_aircraft_by_tools() {
    let mut rig = Rig::new("atelier_vol");
    let mut made = Vec::new();
    for (i, (name, text, family, height)) in [
        ("voilier", "un planeur de 15 m", "plane", 600),
        ("ballon", "une montgolfière", "aerostat", 200),
        ("sauteur", "un parachutiste", "aerostat", 900),
        ("ligne", "un avion de ligne", "plane", 1500),
        ("helico", "un hélicoptère de 2 tonnes", "helicopter", 300),
        ("voltige", "un avion", "plane", 1500),
    ]
    .into_iter()
    .enumerate()
    {
        let mut wish = json!({ "name": name, "text": text, "position": [i * 400, height, 0] });
        if name == "voltige" {
            wish["assist"] = json!(0);
        }
        let v = rig.ok("vehicle_design", wish);
        assert_eq!(v["family"], family, "{v}");
        assert_eq!(v["bench_passed"], true, "{text}\n{}", v["bench"]);
        let bench = v["bench"].to_string();
        let law = match name {
            "voilier" => "finesse",
            "helico" => "autorotation",
            "ligne" => "décrochage",
            _ => "",
        };
        assert!(bench.contains(law), "{law} : {bench}");
        made.push(v["id"].clone());
    }
    let panel = |rig: &mut Rig, id: &Value| {
        rig.ok("vehicle_status", json!({ "id": id }))["instruments"].clone()
    };
    let start = panel(&mut rig, &made[0]);
    assert!(
        num(&start["airspeed_kmh"]) > num(&start["stall_kmh"]),
        "{start}"
    );

    // L'avion sans aide : manche tiré à fond, moteur réduit. Il décroche, l'alarme le dit.
    rig.ok(
        "vehicle_drive",
        json!({ "id": made[5], "throttle": 1, "buttons": ["throttle_down"] }),
    );
    // L'hélicoptère tombe en panne : un appui sur `engine`.
    rig.ok(
        "vehicle_drive",
        json!({ "id": made[4], "buttons": ["engine"] }),
    );
    rig.ok("step", json!({ "n": 2 }));
    rig.ok("vehicle_drive", json!({ "id": made[4] }));
    let mut stalled = false;
    for _ in 0..60 {
        rig.ok("step", json!({ "n": 10 }));
        let alerts = panel(&mut rig, &made[5])["alerts"].to_string();
        stalled |= alerts.contains("DÉCROCHAGE");
    }
    assert!(stalled, "tiré à fond, l'avion décroche");
    let failed = rig.ok("vehicle_status", json!({ "id": made[4] }));
    assert!(
        failed["flags"].to_string().contains("engine_off"),
        "{failed}"
    );
    assert!(
        num(&failed["instruments"]["rotor_percent"]) > 80.0,
        "le rotor tourne sans moteur : {}",
        failed["instruments"]
    );

    // L'IA voit le tableau de bord de ce qu'elle pilote.
    let can_draw = OffscreenRenderer::new(16, 16).is_ok();
    if can_draw {
        rig.ok("screenshot", json!({ "width": 1280, "height": 720 }));
        let png = rig.png.take().unwrap();
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(PathBuf::from(dir).join("instruments.png"), &png).unwrap();
        }
    }
    rig.ok("step", json!({ "n": 1200 }));
    let landed = rig.ok("vehicle_status", json!({ "id": made[4] }));
    let flags = landed["flags"].to_string();
    assert!(
        flags.contains("grounded") && !flags.contains("crashed"),
        "{landed}"
    );
    let glider = panel(&mut rig, &made[0]);
    assert!(num(&glider["height_m"]) > 100.0, "{glider}");
    assert!(num(&glider["climb_ms"]) > -1.5, "{glider}");

    // Le tableau de bord se cache.
    let hidden = rig.ok(
        "vehicle_design",
        json!({ "name": "nu", "example": "avion", "instruments": false }),
    );
    let text = std::fs::read_to_string(rig.assets.join(hidden["type"].as_str().unwrap())).unwrap();
    assert!(text.contains("instruments = false"), "{text}");
}

/// « une voiture rouge », puis « finalement en bleu » ; un vrai camion ; un kart à une place.
#[test]
fn a_color_a_weight_and_seats_are_followed() {
    let mut rig = Rig::new("atelier_couleur");
    let v = rig.ok(
        "vehicle_design",
        json!({ "name": "rouge", "text": "une voiture rouge", "position": [0, 0, 0] }),
    );
    let id = v["id"].clone();
    let model = |rig: &mut Rig| {
        rig.ok("get_component", json!({ "id": id, "name": "Model3d" }))
            .to_string()
    };
    let red = model(&mut rig);
    let set = rig.ok(
        "vehicle_set_params",
        json!({ "id": id, "params": { "color": "bleu" } }),
    );
    assert!(set.to_string().contains("#1f5fd0"), "{set}");
    assert_ne!(model(&mut rig), red, "la voiture est redessinée");

    let truck = rig.ok(
        "vehicle_design",
        json!({ "name": "lourd", "text": "un camion de 40 tonnes", "position": [30, 0, 0] }),
    );
    assert_eq!(truck["bench_passed"], true, "{truck}");
    let kart = rig.ok(
        "vehicle_design",
        json!({ "name": "kart", "text": "un kart vert", "position": [60, 0, 0] }),
    );
    let status = rig.ok("vehicle_status", json!({ "id": kart["id"] }));
    assert_eq!(status["seats"].as_array().unwrap().len(), 1, "{status}");
}
