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

/// Scènes d'essai et plus grand écart perceptuel accepté (réglage « high »). Ces bornes
/// empêchent un recul par rapport aux mesures de `docs/lumiere.md` ; la phase 121 les abaisse.
const SCENES: [(&str, f64); 8] = [
    ("piece_fermee", 0.97),
    ("piece_noire", 0.30),
    ("miroir", 0.25),
    ("metal_rugueux", 0.25),
    ("verre", 0.28),
    ("rue_mouillee_nuit", 0.42),
    ("exterieur_soleil", 0.25),
    ("salle_lampes", 0.30),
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
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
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
    let difference = report["difference"].as_f64().unwrap();
    // Cette pièce est très fausse en temps réel (Lueur ignore les objets lumineux) : l'outil
    // doit le dire. À inverser quand la phase 121 aura corrigé ce défaut.
    assert!(difference > 0.5, "{report}");
    assert_eq!(report["verdict"], "nettement différent de la référence");
    assert_eq!(report["regions"][0]["direction"], "trop sombre");
    assert!(!report["regions"].as_array().unwrap().is_empty());

    // Rien ne reste pour la capture suivante, et les erreurs disent quoi corriger.
    let err = s
        .call("compare_with_reference", json!({"samples": 0}))
        .unwrap_err();
    assert!(err.contains("samples") && err.contains("4096"), "{err}");
    s.call("new_scene", json!({"confirm": true})).ok();
}

/// Mesure des six scènes ; garde-fou contre un recul de la qualité.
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
    for (scene, limit) in SCENES {
        if only.as_deref().is_some_and(|o| o != scene) {
            continue;
        }
        s.load(scene);
        for preset in presets.split(',') {
            let settings = s
                .json("query_entities", json!({"with": ["RenderSettings"]}))
                .unwrap();
            let id = first_id(&settings).unwrap();
            // Diagnostic : SE_OVERRIDE='{"ssao": {"enabled": false}}' coupe un effet pour savoir
            // de quoi vient un écart.
            let mut value: Value = std::env::var("SE_OVERRIDE")
                .map_or_else(|_| json!({}), |v| serde_json::from_str(&v).unwrap());
            value["quality"] = json!(preset);
            s.call(
                "set_component",
                json!({"id": id, "name": "RenderSettings", "value": value}),
            )
            .unwrap();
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
            if preset == "high" && difference > limit {
                failures.push(format!("{scene} : {difference:.3} > {limit}"));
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
