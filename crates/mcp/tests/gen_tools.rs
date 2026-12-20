//! Phase 46 : l'IA génère un modèle, une texture et un son par MCP, puis place le modèle.

#![allow(clippy::unwrap_used)]

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

fn call(
    engine: &mut Engine,
    history: &mut CommandHistory,
    assets: &std::path::Path,
    tool: &str,
    args: Value,
) -> Result<String, String> {
    let mut run = RunState::default();
    let mut log = McpLog::default();
    let (req, mut rx) = McpRequest::new("ia", tool, args);
    let mut ctx = ToolContext {
        engine,
        history,
        run: &mut run,
        log: &mut log,
        assets_root: assets,
        screenshot: None,
        asset_server: None,
    };
    handle_request(&mut ctx, req);
    rx.try_recv().unwrap().map(|c| {
        c.into_iter()
            .filter_map(|c| match c {
                ToolContent::Text(t) => Some(t),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    })
}

#[test]
fn ai_generates_content_and_places_it() {
    let assets = std::env::temp_dir().join(format!("se_mcp_gen_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&assets);
    std::fs::create_dir_all(&assets).unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    let mut history = CommandHistory::default();
    let mut c = |tool: &str, args: Value| call(&mut engine, &mut history, &assets, tool, args);

    let guide = c("get_style_guide", json!({})).unwrap();
    assert!(
        guide.contains("puits") && guide.contains("feuillage"),
        "{guide}"
    );
    c(
        "set_style_guide",
        json!({"palette": {"toit": "#3a6ea5"}, "name": "village bleu"}),
    )
    .unwrap();
    let out = c(
        "generate_model",
        json!({"prompt": "un vieux puits", "name": "puits"}),
    )
    .unwrap();
    assert!(
        out.contains("generated/puits.glb") && out.contains("note de style"),
        "{out}"
    );
    assert!(assets.join("generated/puits_lod2.glb").exists());
    // Remplacer demande une confirmation.
    let err = c(
        "generate_model",
        json!({"prompt": "un vieux puits", "name": "puits"}),
    )
    .unwrap_err();
    assert!(err.contains("confirmation requise"), "{err}");
    let err = c(
        "generate_model",
        json!({"prompt": "une fusée", "name": "fusee"}),
    )
    .unwrap_err();
    assert!(err.contains("objets du générateur intégré"), "{err}");
    c(
        "generate_texture",
        json!({"prompt": "pavés de pierre", "name": "paves", "size": 64}),
    )
    .unwrap();
    c(
        "generate_sound",
        json!({"prompt": "pièce ramassée", "name": "piece"}),
    )
    .unwrap();
    c(
        "generate_voice",
        json!({"text": "Bonjour !", "name": "bonjour"}),
    )
    .unwrap();
    let placed = c(
        "create_entity",
        json!({"components": {"Name": "puits", "Model3d": {"model": "generated/puits.glb"},
                              "Transform3d": {"translation": [2, 0, 1]}}}),
    )
    .unwrap();
    assert!(placed.contains("\"id\""), "{placed}");
    let manifest = std::fs::read_to_string(assets.join("generated/generated.json")).unwrap();
    assert!(
        manifest.contains("\"version\": 1") && manifest.contains("bonjour.wav"),
        "{manifest}"
    );
    let _ = std::fs::remove_dir_all(&assets);
}
