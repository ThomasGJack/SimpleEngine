//! Phase 193 : « fais son portrait à contre-jour et compare-le à la référence », par MCP.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Session {
    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let assets = self.assets.clone();
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &assets,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.blocking_recv().unwrap()
    }
}

fn table(reply: &[ToolContent]) -> Value {
    let texts = reply.iter().filter_map(|c| match c {
        ToolContent::Text(t) => serde_json::from_str(t).ok(),
        _ => None,
    });
    texts.into_iter().next().unwrap()
}

/// Réglages de l'environnement : `SE_PORTRAIT_SIZE` (largeur), `SE_PORTRAIT_SAMPLES`,
/// `SE_PORTRAIT_DIR` (garde l'image).
#[test]
fn a_sentence_becomes_a_portrait_compared_with_the_reference() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut engine = Engine::new(20.0).unwrap();
    se_character::install_character(&mut engine).unwrap();
    client::character_view::install_preview(&mut engine.world, assets.clone());
    let mut ia = Session {
        engine,
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets,
    };
    let asked = |name: &str, or: u32| {
        let given = std::env::var(name).ok().and_then(|v| v.parse().ok());
        given.unwrap_or(or)
    };
    let made = ia
        .call(
            "figure_create",
            json!({ "description": "femme noire aux longs cheveux bouclés, sans chapeau", "seed": 5 }),
        )
        .unwrap();
    let id = table(&made)["id"].clone();
    let width = asked("SE_PORTRAIT_SIZE", 160);
    let shot = ia.call(
        "character_portrait",
        json!({
            "id": id,
            "light": "contre-jour",
            "width": width,
            "height": width * 5 / 4,
            "samples": asked("SE_PORTRAIT_SAMPLES", 32),
        }),
    );
    let reply = match shot {
        Ok(reply) => reply,
        Err(e) => {
            assert!(
                std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"),
                "GPU requis : {e}"
            );
            eprintln!("portrait ignoré (pas de GPU) : {e}");
            return;
        }
    };
    let Some(ToolContent::Png(png)) = reply.first() else {
        panic!("image attendue : {reply:?}");
    };
    if let Ok(dir) = std::env::var("SE_PORTRAIT_DIR") {
        std::fs::write(Path::new(&dir).join("portrait.png"), png).unwrap();
    }
    let gaps = table(&reply);
    println!("{gaps:#}");
    // Sans lancer de rayons, l'image du jeu arrive seule, et la réponse le dit.
    if gaps["note"].is_null() {
        assert!(gaps["zones"].as_array().unwrap().len() >= 2, "{gaps}");
        let gap = gaps["ecart_visage_pourcent"].as_f64().unwrap();
        // Cas le plus dur : cheveux blancs à contre-jour sur une peau foncée. Avec 4 tirages par
        // pixel, le bruit de la référence ajoutait 16 points ; à 96, l'écart est de 24,6 %.
        assert!(gap < 30.0, "{gaps}");
    }
    let wrong = ia.call("character_portrait", json!({ "id": id, "light": "néon" }));
    assert!(wrong.unwrap_err().contains("contre-jour"));
}
