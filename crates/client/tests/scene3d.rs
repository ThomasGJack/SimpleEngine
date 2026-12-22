//! Validation phase 17 : la scène 3D exportée de Blender (`assets/scenes/village3d.sescene`)
//! s'affiche, et l'IA la modifie via les outils MCP (création, déplacement, capture, undo).
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
//! `SE_SHOT_DIR=dossier` enregistre les captures pour les regarder.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::{ImageData, ModelData, TextureFilter};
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

fn different_pixels(a: &ImageData, b: &ImageData) -> usize {
    a.rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba().as_chunks::<4>().0.iter())
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 8))
        .count()
}

fn distinct_colors(image: &ImageData) -> usize {
    let mut colors: Vec<[u8; 4]> = image
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| [p[0] & 0xF0, p[1] & 0xF0, p[2] & 0xF0, 255])
        .collect();
    colors.sort_unstable();
    colors.dedup();
    colors.len()
}

#[test]
fn blender_models_load_with_materials_and_textures() {
    let village = ModelData::from_glb_file(assets().join("models/village.glb")).unwrap();
    assert!(
        village.meshes.len() >= 15,
        "{} maillages",
        village.meshes.len()
    );
    assert!(village.triangle_count() > 1000);
    assert_eq!(village.images.len(), 1, "texture des caisses");
    let gold = village
        .materials
        .iter()
        .find(|m| m.name == "metal")
        .unwrap();
    assert!(gold.metallic > 0.9 && gold.roughness < 0.5);
    let (min, max) = village.bounds().unwrap();
    // Blender (Z vers le haut) → glTF (Y vers le haut) : le sol est à y = 0, la maison monte.
    assert!(min.y.abs() < 0.01 && max.y > 3.0, "{min} {max}");
    let barrel = ModelData::from_glb_file(assets().join("models/tonneau.glb")).unwrap();
    assert!(barrel.bounds().unwrap().1.y > 0.9);
}

#[test]
fn ai_edits_blender_scene_through_mcp() {
    let mut session = Session {
        engine: Engine::new(20.0).unwrap(),
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        capturer: Capturer::new(assets(), TextureFilter::Linear),
    };
    let loaded = session
        .call("load_scene", json!({"path": "scenes/village3d.sescene"}))
        .unwrap();
    assert!(
        matches!(&loaded[0], ToolContent::Text(t) if t.contains("3 entités")),
        "{loaded:?}"
    );

    let Some(before) = session.screenshot("1_village") else {
        return;
    };
    // Une vraie scène : ciel, herbe, murs, toit, ombres… pas une image unie.
    assert!(
        distinct_colors(&before) > 40,
        "{} couleurs",
        distinct_colors(&before)
    );

    // L'IA ajoute un tonneau devant la maison.
    let created = session
        .call(
            "create_entity",
            json!({"components": {
                "Name": "tonneau",
                "Model3d": {"model": "models/tonneau.glb"},
                "Transform3d": {"translation": [1.5, 0.0, 3.5], "scale": [1.5, 1.5, 1.5]}
            }}),
        )
        .unwrap();
    let id = created
        .iter()
        .find_map(|c| match c {
            ToolContent::Json(v) => v["id"].as_u64(),
            ToolContent::Text(t) => serde_json::from_str::<Value>(t).ok()?["id"].as_u64(),
            ToolContent::Png(_) => None,
        })
        .unwrap();
    let with_barrel = session.screenshot("2_tonneau_ajoute").unwrap();
    assert!(different_pixels(&before, &with_barrel) > 300);

    // Puis le déplace et le tourne.
    session
        .call(
            "set_component",
            json!({"id": id, "name": "Transform3d",
                   "value": {"translation": [-3.0, 0.0, 3.0], "rotation": [0, 45, 0], "scale": [2, 2, 2]}}),
        )
        .unwrap();
    let moved = session.screenshot("3_tonneau_deplace").unwrap();
    assert!(different_pixels(&with_barrel, &moved) > 300);
    let read = session
        .call("get_component", json!({"id": id, "name": "Transform3d"}))
        .unwrap();
    assert!(format!("{read:?}").contains("-3.0"), "{read:?}");

    // La caméra aussi est un composant : l'IA change de point de vue.
    session
        .call(
            "set_component",
            json!({"id": 1, "name": "Transform3d", "value": {"translation": [-12, 4, 6]}}),
        )
        .unwrap();
    let other_view = session.screenshot("4_autre_vue").unwrap();
    assert!(different_pixels(&moved, &other_view) > 10_000);

    // Point de vue libre de l'IA (sans toucher à la scène) : vue de dessus.
    let reply = session
        .call(
            "screenshot",
            json!({"width": 160, "height": 90, "eye": [0, 30, 0.1], "look_at": [0, 0, 0]}),
        )
        .unwrap();
    assert!(reply.iter().any(|c| matches!(c, ToolContent::Png(_))));
    let bad = session
        .call("screenshot", json!({"eye": [1, 2]}))
        .unwrap_err();
    assert!(bad.contains("3 nombres"), "{bad}");

    // Undo ×2 : retour à la vue d'origine et au tonneau non déplacé.
    session.call("undo", json!({})).unwrap();
    session.call("undo", json!({})).unwrap();
    // L'undo se vérifie d'abord sur l'état : le tonneau est revenu à sa place d'origine.
    let read = session
        .call("get_component", json!({"id": id, "name": "Transform3d"}))
        .unwrap();
    let text = format!("{read:?}");
    assert!(text.contains("1.5") && !text.contains("-3.0"), "{text}");
    // Puis à l'image : même vue que « tonneau ajouté », donc même image au bit près (phase
    // 105 : une capture ne garde rien des précédentes).
    // La vue de dessus a une autre taille : le rendu a été recréé et les modèles rechargés
    // dans un autre ordre, ce qui ne doit rien changer non plus.
    let undone = session.screenshot("5_apres_undo").unwrap();
    let exact = with_barrel
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(undone.rgba().as_chunks::<4>().0)
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(exact, 0, "{exact} px d'écart après undo");
}
