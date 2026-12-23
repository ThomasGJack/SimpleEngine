//! Validation phase 19 (partie automatisable) : chaque effet du pipeline HDR se règle par MCP
//! (`set_render_quality`, `set_render_effect`, `get_render_settings`), change la capture, et
//! s'annule avec `undo`.
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
//! `SE_SHOT_DIR=dossier` enregistre les captures avant / après.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::DirectionalLight;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::{ImageData, TextureFilter};
use serde_json::{Value, json};

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
}

impl Session {
    fn new() -> Self {
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            capturer: Capturer::new(assets(), TextureFilter::Linear),
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let assets = assets();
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

    fn ok(&mut self, tool: &str, args: Value) -> Vec<ToolContent> {
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
    }

    fn screenshot(&mut self, name: &str) -> Option<ImageData> {
        let reply = match self.call("screenshot", json!({"width": 480, "height": 270})) {
            Ok(reply) => reply,
            Err(err) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("test GPU ignoré : {err}");
                return None;
            }
            Err(err) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {err}"),
        };
        let png = reply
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
        Some(ImageData::from_png_bytes(&png, name).unwrap())
    }
}

fn json_of(content: &[ToolContent]) -> Value {
    content
        .iter()
        .find_map(|c| match c {
            ToolContent::Text(t) => serde_json::from_str(t).ok(),
            ToolContent::Json(v) => Some(v.clone()),
            ToolContent::Png(_) => None,
        })
        .unwrap()
}

fn different_pixels(a: &ImageData, b: &ImageData) -> usize {
    a.rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba().as_chunks::<4>().0.iter())
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 6))
        .count()
}

fn mean_saturation(image: &ImageData) -> f32 {
    let px = image.rgba().as_chunks::<4>().0.iter();
    let n = px.len().max(1) as f32;
    px.map(|p| {
        let max = p[0].max(p[1]).max(p[2]) as f32;
        let min = p[0].min(p[1]).min(p[2]) as f32;
        max - min
    })
    .sum::<f32>()
        / n
}

#[test]
fn every_effect_is_driven_by_mcp_and_changes_the_image() {
    let mut s = Session::new();
    s.ok("load_scene", json!({"path": "scenes/village3d.sescene"}));
    // Soleil de fin d'après-midi : à midi, la clarté du village est déjà celle que vise
    // l'exposition automatique, qui n'a alors rien à corriger.
    let world = &mut s.engine.world;
    for mut sun in world.query::<&mut DirectionalLight>().iter_mut(world) {
        sun.intensity = 1.0;
    }

    // Référence « avant » : préréglage bas, effets coupés (rendu de la phase 17).
    s.ok("set_render_quality", json!({"quality": "low"}));
    for (effect, value) in [
        ("anti_aliasing", json!("none")),
        ("exposure", json!({"auto": false})),
        ("bloom", json!({"enabled": false})),
        ("color_grading", json!({"enabled": false})),
    ] {
        s.ok(
            "set_render_effect",
            json!({"effect": effect, "settings": value}),
        );
    }
    let Some(before) = s.screenshot("00_avant") else {
        return;
    };

    // Les réglages effectifs et le GPU sont lisibles par l'IA.
    let info = json_of(&s.ok("get_render_settings", json!({})));
    assert_eq!(info["scene_settings"]["quality"], "low");
    assert_eq!(info["effective"]["bloom"]["enabled"], false);
    assert!(
        info["gpu"].as_str().is_some_and(|g| !g.is_empty()),
        "{info}"
    );
    assert!(info["detected_quality"].is_string(), "{info}");

    // (nom, effet, réglage, pixels changés au minimum)
    let cases = [
        (
            "01_bloom",
            "bloom",
            json!({"enabled": true, "intensity": 1.0, "threshold": 0.4}),
            5_000,
        ),
        (
            "02_exposition_auto",
            "exposure",
            json!({"auto": true}),
            20_000,
        ),
        (
            "03_compensation",
            "exposure",
            json!({"compensation": 1.0}),
            20_000,
        ),
        ("04_tonemap_agx", "tonemap", json!("agx"), 20_000),
        (
            "05_noir_et_blanc",
            "color_grading",
            json!({"enabled": true, "saturation": 0.0}),
            20_000,
        ),
        (
            "06_lut_sepia",
            "color_grading",
            json!({"enabled": true, "lut": "luts/sepia.png"}),
            20_000,
        ),
        (
            "07_vignette",
            "vignette",
            json!({"enabled": true, "intensity": 0.8}),
            10_000,
        ),
        (
            "08_grain",
            "grain",
            json!({"enabled": true, "intensity": 1.0}),
            10_000,
        ),
        (
            "09_aberration",
            "chromatic_aberration",
            json!({"enabled": true, "intensity": 1.0}),
            300,
        ),
        (
            "10_profondeur_de_champ",
            "depth_of_field",
            json!({"enabled": true, "focus_distance": 4.0, "focus_range": 1.0, "max_blur": 12.0}),
            2_000,
        ),
        (
            "11_ssao",
            "ssao",
            json!({"enabled": true, "intensity": 2.0, "radius": 1.0}),
            300,
        ),
        (
            "12_ssr",
            "ssr",
            json!({"enabled": true, "intensity": 1.0}),
            1,
        ),
        ("13_fxaa", "anti_aliasing", json!("fxaa"), 50),
        ("14_smaa", "anti_aliasing", json!("smaa"), 50),
        ("15_msaa", "msaa", json!(4), 50),
        ("16_echelle_50", "render_scale", json!(0.5), 300),
    ];
    for (name, effect, value, min_changed) in cases {
        s.ok(
            "set_render_effect",
            json!({"effect": effect, "settings": value}),
        );
        let after = s.screenshot(name).unwrap();
        let changed = different_pixels(&before, &after);
        assert!(
            changed >= min_changed,
            "{name} : {changed} pixels changés (≥ {min_changed} attendus)"
        );
        if name == "05_noir_et_blanc" {
            assert!(mean_saturation(&after) < 3.0, "{}", mean_saturation(&after));
        }
        // undo revient exactement à la référence.
        s.ok("undo", json!({}));
        let restored = s.screenshot("restaure").unwrap();
        assert_eq!(
            different_pixels(&before, &restored),
            0,
            "{name} : undo n'a pas restauré l'image"
        );
    }

    // Les préréglages complets, pour les captures « après ».
    for quality in ["low", "medium", "high", "ultra"] {
        s.ok("set_render_quality", json!({"quality": quality}));
        let shot = s.screenshot(&format!("20_prereglage_{quality}")).unwrap();
        assert!(different_pixels(&before, &shot) > 1_000, "{quality}");
    }
}

#[test]
fn bad_settings_get_readable_errors() {
    let mut s = Session::new();
    s.ok("load_scene", json!({"path": "scenes/village3d.sescene"}));
    let err = s
        .call(
            "set_render_effect",
            json!({"effect": "blom", "settings": {}}),
        )
        .unwrap_err();
    assert!(err.contains("blom") && err.contains("bloom"), "{err}");
    let err = s
        .call(
            "set_render_effect",
            json!({"effect": "bloom", "settings": {"intensiti": 1}}),
        )
        .unwrap_err();
    assert!(
        err.contains("intensiti") && err.contains("intensity"),
        "{err}"
    );
    let err = s
        .call("set_render_quality", json!({"quality": "max"}))
        .unwrap_err();
    assert!(err.contains("ultra"), "{err}");

    // Le composant est créé une seule fois, puis modifié (fusion des champs).
    s.ok(
        "set_render_effect",
        json!({"effect": "bloom", "settings": {"intensity": 0.5}}),
    );
    s.ok(
        "set_render_effect",
        json!({"effect": "bloom", "settings": {"threshold": 2.0}}),
    );
    let info = json_of(&s.ok("get_render_settings", json!({})));
    assert_eq!(
        info["scene_settings"]["bloom"],
        json!({"intensity": 0.5, "threshold": 2.0})
    );
    let entities = json_of(&s.ok("query_entities", json!({"with": ["RenderSettings"]})));
    assert_eq!(entities["total"], 1, "{entities}");
    // Un champ à null revient au préréglage ; l'effet à null retire toute la surcharge.
    s.ok(
        "set_render_effect",
        json!({"effect": "bloom", "settings": {"threshold": null}}),
    );
    let info = json_of(&s.ok("get_render_settings", json!({})));
    assert_eq!(info["scene_settings"]["bloom"], json!({"intensity": 0.5}));
    s.ok(
        "set_render_effect",
        json!({"effect": "bloom", "settings": null}),
    );
    let info = json_of(&s.ok("get_render_settings", json!({})));
    assert!(info["scene_settings"].get("bloom").is_none(), "{info}");
}
