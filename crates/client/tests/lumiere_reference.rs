//! Phase 149 — Lumière de référence, pilotée uniquement par MCP : l'IA charge une scène
//! d'essai (`load_scene`), la compare à l'image de référence (`compare_with_reference`) et lit
//! où et de combien le rendu temps réel s'écarte.
//!
//! Le tableau de `docs/lumiere.md` vient de `measure_all_scenes` (ignoré par défaut, à lancer
//! sur un vrai GPU) :
//!
//! ```text
//! SE_SHOT_DIR=captures cargo test --release -p client --test lumiere_reference -- --ignored --nocapture
//! ```
//!
//! Sans ray tracing matériel, les tests vérifient que le refus est lisible.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::TextureFilter;
use serde_json::{Value, json};

/// Scènes d'essai et plus grand écart perceptuel accepté en « high » et en « ultra ». Ces bornes
/// empêchent un recul par rapport aux mesures de `docs/lumiere.md`.
const SCENES: [(&str, f64, f64); 11] = [
    ("piece_fenetre", 0.16, 0.14),
    ("piece_fermee", 0.24, 0.07),
    ("piece_noire", 0.02, 0.01),
    ("miroir", 0.15, 0.06),
    ("metal_rugueux", 0.15, 0.07),
    ("verre", 0.18, 0.05),
    ("rue_mouillee_nuit", 0.40, 0.31),
    ("exterieur_soleil", 0.14, 0.07),
    ("salle_lampes", 0.19, 0.12),
    ("piscine", 0.13, 0.12),
    ("verres_soleil", 0.10, 0.10),
];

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
        Self::of(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets"))
    }

    /// Session dont les assets sont dans `root`.
    fn of(root: PathBuf) -> Self {
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Linear),
            root,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, req: &ScreenshotRequest| capturer.capture(engine, req);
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

    fn json(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        Ok(json_of(&self.call(tool, args)?))
    }

    /// Vrai si ce GPU sait calculer la référence.
    fn can_trace(&mut self) -> bool {
        let caps = self.json("get_render_capabilities", json!({})).unwrap();
        let yes = caps["path_tracing"].as_bool().unwrap_or(false);
        if !yes {
            assert!(
                std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1")
                    || caps["path_tracing"].is_boolean(),
                "GPU requis (SE_REQUIRE_GPU=1) : {caps}"
            );
            println!("référence indisponible : {caps}");
        }
        yes
    }

    fn load(&mut self, scene: &str) {
        self.call(
            "load_scene",
            json!({"path": format!("scenes/lumiere/{scene}.sescene"), "confirm": true}),
        )
        .unwrap();
    }

    fn settings(&mut self, value: Value) {
        let found = self
            .json("query_entities", json!({"with": ["RenderSettings"]}))
            .unwrap();
        let id = first_id(&found).unwrap();
        self.call(
            "set_component",
            json!({"id": id, "name": "RenderSettings", "value": value}),
        )
        .unwrap();
    }
}

fn json_of(content: &[ToolContent]) -> Value {
    content
        .iter()
        .find_map(|c| match c {
            ToolContent::Json(v) => Some(v.clone()),
            ToolContent::Text(t) => serde_json::from_str(t).ok(),
            ToolContent::Png(_) => None,
        })
        .unwrap()
}

fn save(name: &str, content: &[ToolContent]) {
    let Ok(dir) = std::env::var("SE_SHOT_DIR") else {
        return;
    };
    std::fs::create_dir_all(&dir).unwrap();
    let pngs = content.iter().filter_map(|c| match c {
        ToolContent::Png(bytes) => Some(bytes),
        _ => None,
    });
    for (bytes, kind) in pngs.zip(["temps_reel", "reference", "ecart"]) {
        std::fs::write(
            PathBuf::from(&dir).join(format!("{name}_{kind}.png")),
            bytes,
        )
        .unwrap();
    }
}

/// Outil complet : trois images, mesure, zones ; erreurs lisibles.
#[test]
fn an_ai_compares_a_scene_with_the_reference() {
    let mut s = Session::new();
    let traced = s.can_trace();
    s.load("piece_fermee");
    s.settings(json!({"quality": "high"}));
    let args = json!({"width": 192, "height": 108, "samples": 32, "bounces": 4});
    let reply = s.call("compare_with_reference", args);
    if !traced {
        let err = reply.unwrap_err();
        assert!(err.contains("indisponible"), "{err}");
        return;
    }
    let reply = reply.unwrap();
    save("outil", &reply);
    let images = reply
        .iter()
        .filter(|c| matches!(c, ToolContent::Png(_)))
        .count();
    assert_eq!(images, 3);
    let report = json_of(&reply);
    println!("{report:#}");
    assert_eq!(report["samples"], 32);
    assert_eq!(report["emitters"], 1, "panneau du plafond : {report}");
    assert_eq!(report["skipped"], 0);
    // Seul le panneau du plafond éclaire cette pièce (phase 121).
    let ratio = report["luminance_ratio"].as_f64().unwrap();
    assert!((0.85..1.25).contains(&ratio), "{report}");
    assert!(report["difference"].as_f64().unwrap() < 0.4, "{report}");

    // Sans éclairage indirect calculé, une pièce éteinte n'est pas noire : l'outil doit le dire.
    s.load("piece_noire");
    s.settings(json!({"quality": "low"}));
    let args = json!({"width": 96, "height": 54, "samples": 4, "bounces": 2});
    let report = json_of(&s.call("compare_with_reference", args).unwrap());
    assert!(report["difference"].as_f64().unwrap() > 0.5, "{report}");
    assert_eq!(report["verdict"], "nettement différent de la référence");
    assert_eq!(report["regions"][0]["direction"], "trop clair");

    // Rien ne reste pour la capture suivante, et les erreurs disent quoi corriger.
    let err = s
        .call("compare_with_reference", json!({"samples": 0}))
        .unwrap_err();
    assert!(err.contains("samples") && err.contains("4096"), "{err}");
    s.call("new_scene", json!({"confirm": true})).ok();
}

/// Phase 186 : « donne-moi les lux sur la feuille », la nuit puis le jour. Les valeurs viennent du
/// calcul de référence 11 (189,7 et 1756 lux).
#[test]
fn an_ai_reads_the_light_on_a_sheet() {
    let mut s = Session::new();
    let traced = s.can_trace();
    for (scene, lux, tolerance, words) in [
        ("piece_reference_nuit", 189.7, 0.03, "soir"),
        ("piece_reference_jour", 1756.0, 0.05, "jour"),
    ] {
        s.load(scene);
        s.settings(json!({"quality": "low", "light_scale": "real"}));
        let found = s
            .json("query_entities", json!({"name_contains": "feuille A4"}))
            .unwrap();
        let id = first_id(&found).unwrap();
        let args = json!({"id": id, "width": 96, "height": 54});
        let reply = s.call("light_measure", args);
        if !traced {
            let err = reply.unwrap_err();
            assert!(err.contains("ray tracing"), "{err}");
            return;
        }
        let reply = reply.unwrap();
        assert!(matches!(reply[0], ToolContent::Png(_)));
        let read = json_of(&reply);
        println!("{scene} : {read}");
        let got = read["lux"].as_f64().unwrap();
        assert!((got / lux - 1.0).abs() < tolerance, "{scene} : {read}");
        let parts = read["direct_lux"].as_f64().unwrap() + read["bounce_lux"].as_f64().unwrap();
        assert!((parts / got - 1.0).abs() < 1e-3, "{read}");
        assert!(read["usual"].as_str().unwrap().contains(words), "{read}");
    }
    // Rien à mesurer là : dire quoi donner.
    let err = s.call("light_measure", json!({})).unwrap_err();
    assert!(err.contains("id") && err.contains("at"), "{err}");
    let err = s.call("light_measure", json!({"id": 99_999})).unwrap_err();
    assert!(err.contains("99999"), "{err}");
}

/// Clarté moyenne d'une image (0 à 255), et part de ses pixels tout blancs ou tout noirs.
fn readable(content: &[ToolContent]) -> (f64, f64) {
    let png = content.iter().find_map(|c| match c {
        ToolContent::Png(bytes) => Some(bytes),
        _ => None,
    });
    let image = image::load_from_memory(png.unwrap()).unwrap().to_luma8();
    let count = f64::from(image.width() * image.height());
    let sum: f64 = image.pixels().map(|p| f64::from(p.0[0])).sum();
    let lost = image.pixels().filter(|p| !(4..=251).contains(&p.0[0]));
    (sum / count, lost.count() as f64 / count)
}

/// Phase 186 : un débutant crée un projet, y pose une pièce avec une fenêtre et une ampoule choisie
/// en watts. De jour comme de nuit, l'image se lit sans toucher à l'exposition ni aux rebonds, et
/// « donne-moi les lux sur la table » répond.
#[test]
fn a_beginner_room_reads_by_day_and_by_night() {
    let parent = std::env::temp_dir().join(format!("se-piece-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&parent);
    std::fs::create_dir_all(&parent).unwrap();
    let project = se_starter::create_project("Ma pièce", &parent, "vide").unwrap();
    let mut s = Session::of(project.dir.join("assets"));
    if !s.can_trace() {
        return;
    }
    let mut block = |name: &str, at: [f64; 3], size: [f64; 3], color: [f64; 4]| {
        let made = s.json(
            "create_entity",
            json!({"components": {
                "Name": name,
                "Transform3d": {"translation": at, "scale": size},
                "Model3d": {"model": "@cube"},
                "Material3d": {"base_color": color, "roughness": 0.8},
            }}),
        );
        first_id(&made.unwrap()).unwrap()
    };
    let (white, wood) = ([0.8, 0.8, 0.78, 1.0], [0.5, 0.33, 0.2, 1.0]);
    block("sol", [0.0, -0.1, 0.0], [5.0, 0.2, 4.0], wood);
    block("plafond", [0.0, 2.6, 0.0], [5.4, 0.2, 4.4], white);
    block("mur du fond", [0.0, 1.25, -2.1], [5.4, 2.5, 0.2], white);
    block("mur de devant", [0.0, 1.25, 2.1], [5.4, 2.5, 0.2], white);
    block("mur gauche", [-2.6, 1.25, 0.0], [0.2, 2.5, 4.0], white);
    // Le mur de droite laisse une fenêtre de 1,4 m sur 1,2 m.
    block("allège", [2.6, 0.45, 0.0], [0.2, 0.9, 4.0], white);
    block("linteau", [2.6, 2.3, 0.0], [0.2, 0.4, 4.0], white);
    block("trumeau 1", [2.6, 1.5, -1.35], [0.2, 1.2, 1.3], white);
    block("trumeau 2", [2.6, 1.5, 1.35], [0.2, 1.2, 1.3], white);
    let table = block("table", [0.0, 0.72, 0.0], [1.2, 0.06, 0.8], wood);
    s.call(
        "create_entity",
        json!({"components": {
            "Name": "caméra",
            "Transform3d": {"translation": [-2.2, 1.6, 1.7]},
            "Camera3d": {"target": [0.6, 0.9, -0.6], "fov": 65},
        }}),
    )
    .unwrap();

    // Qualité trouvée pour cette machine, puis celle d'une carte avec ray tracing.
    let view = json!({"width": 320, "height": 180});
    let shoot = |s: &mut Session, name: &str| {
        let shot = s.call("screenshot", view.clone()).unwrap();
        save(name, &shot);
        let (mean, lost) = readable(&shot);
        println!("{name} : clarté {mean:.0}, perdu {lost:.3}");
        assert!((50.0..200.0).contains(&mean), "{name} : clarté {mean}");
        assert!(lost < 0.12, "{name} : {lost} de l'image perdue");
    };
    for (hour, watts, low, high) in [(11.0, None, 100.0, 20_000.0), (23.0, Some(10), 60.0, 400.0)] {
        s.call("set_time_of_day", json!({"hour": hour})).unwrap();
        if let Some(watts) = watts {
            let lamp = json!({"kind": "point", "position": [0, 2.2, 0], "watts": watts});
            let made = s.json("light_add", lamp).unwrap();
            println!("lampe : {made}");
        }
        let lit = s.json("light_measure", json!({"id": table, "image": false}));
        let lit = lit.unwrap();
        println!("{hour} h : {lit}");
        let lux = lit["lux"].as_f64().unwrap();
        assert!((low..high).contains(&lux), "{hour} h : {lit}");
        if let Some(watts) = watts {
            // Une ampoule de 10 W donne 1000 lumens, quelle que soit sa couleur, à 1,45 m.
            let want = f64::from(watts) * 100.0 / (4.0 * std::f64::consts::PI * 1.45 * 1.45);
            let direct = lit["direct_lux"].as_f64().unwrap();
            assert!(
                (direct / want - 1.0).abs() < 0.02,
                "{want} lux attendus : {lit}"
            );
        }
        shoot(&mut s, &format!("debutant_{hour}_auto"));
        let quality = |q| json!({"components": {"RenderSettings": {"quality": q}}});
        for name in ["medium", "high"] {
            let made = s.json("create_entity", quality(name)).unwrap();
            shoot(&mut s, &format!("debutant_{hour}_{name}"));
            let id = first_id(&made).unwrap();
            s.call("delete_entity", json!({"id": id, "confirm": true}))
                .unwrap();
        }
    }
    let _ = std::fs::remove_dir_all(&parent);
}

/// Phase 121 : une pièce noire s'éclaire d'une phrase (« ajoute une dalle de 3000 lumens au
/// plafond »), et le jeu montre la même lumière que la référence.
#[test]
fn an_ai_lights_a_dark_room() {
    let mut s = Session::new();
    if !s.can_trace() {
        return;
    }
    s.load("piece_noire");
    s.settings(json!({"quality": "high"}));
    let args = json!({"width": 96, "height": 54, "samples": 64, "bounces": 4});
    let dark = json_of(&s.call("compare_with_reference", args.clone()).unwrap());
    assert!(dark["difference"].as_f64().unwrap() < 0.02, "{dark}");
    s.call(
        "light_add",
        json!({"kind": "panel", "position": [0, 2.8, 0], "lumens": 3000, "size": [1.2, 0.6]}),
    )
    .unwrap();
    let reply = s.call("compare_with_reference", args).unwrap();
    save("piece_eclairee", &reply);
    let lit = json_of(&reply);
    assert_eq!(lit["emitters"], 1, "{lit}");
    let ratio = lit["luminance_ratio"].as_f64().unwrap();
    assert!((0.8..1.25).contains(&ratio), "{lit}");
    assert!(lit["difference"].as_f64().unwrap() < 0.4, "{lit}");
}

/// Mesure des huit scènes ; garde-fou contre un recul de la qualité.
#[test]
#[ignore = "mesure complète : quelques secondes sur un vrai GPU, quelques minutes sans"]
fn measure_all_scenes() {
    let mut s = Session::new();
    if !s.can_trace() {
        return;
    }
    let only = std::env::var("SE_SCENE").ok();
    let presets = std::env::var("SE_PRESETS").unwrap_or_else(|_| "high".to_owned());
    let samples: u32 = std::env::var("SE_SAMPLES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1024);
    let height: u32 = std::env::var("SE_HEIGHT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(360);
    println!("| Scène | Préréglage | Écart moyen | Pixels faux | Luminosité | Pire zone |");
    println!("|---|---|---|---|---|---|");
    let mut failures = Vec::new();
    for (scene, high, ultra) in SCENES {
        if only.as_deref().is_some_and(|o| o != scene) {
            continue;
        }
        s.load(scene);
        for preset in presets.split(',') {
            // Diagnostic : SE_OVERRIDE='{"ssao": {"enabled": false}}' coupe un effet pour savoir
            // de quoi vient un écart.
            let mut value: Value = std::env::var("SE_OVERRIDE")
                .map_or_else(|_| json!({}), |v| serde_json::from_str(&v).unwrap());
            value["quality"] = json!(preset);
            s.settings(value);
            let reply = s
                .call(
                    "compare_with_reference",
                    json!({"width": height * 16 / 9, "height": height, "samples": samples}),
                )
                .unwrap();
            save(&format!("{scene}_{preset}"), &reply);
            let r = json_of(&reply);
            let difference = r["difference"].as_f64().unwrap();
            println!(
                "| {scene} | {preset} | {difference:.3} | {:.0} % | ×{:.2} | {} ({}, {}) |",
                r["visible_share"].as_f64().unwrap() * 100.0,
                r["luminance_ratio"].as_f64().unwrap(),
                r["regions"][0]["direction"]
                    .as_str()
                    .unwrap_or("aucune zone"),
                r["regions"][0]["rect"][0],
                r["regions"][0]["rect"][1],
            );
            let limit = match preset {
                "high" => high,
                "ultra" => ultra,
                _ => 1.0,
            };
            if difference > limit {
                failures.push(format!("{scene}, {preset} : {difference:.3} > {limit}"));
            }
        }
    }
    assert!(failures.is_empty(), "recul du rendu : {failures:?}");
}

fn first_id(value: &Value) -> Option<u64> {
    match value {
        Value::Object(map) => map
            .get("id")
            .and_then(Value::as_u64)
            .or_else(|| map.values().find_map(first_id)),
        Value::Array(list) => list.iter().find_map(first_id),
        _ => None,
    }
}
