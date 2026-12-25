//! « Garde la physique sous 3 ms » par MCP : le budget est posé, la réponse dit ce qui est allégé
//! et l'erreur que cela coûte (phase 184).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

struct Game {
    engine: Engine,
    history: CommandHistory,
}

impl Game {
    fn new() -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics_components(&mut engine.registry).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_destruction::register_destruction_components(&mut engine.registry).unwrap();
        se_liquid::install_liquids(&mut engine);
        let config = se_physics::Physics3dConfig::default();
        se_destruction::install_physics_with_destruction(&mut engine, config);
        Self {
            engine,
            history: CommandHistory::default(),
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let (request, rx) = McpRequest::new("test", tool, args);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut RunState::default(),
            log: &mut McpLog::default(),
            assets_root: &std::env::temp_dir(),
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        let content = rx.blocking_recv().unwrap()?;
        Ok(match content.into_iter().next() {
            Some(ToolContent::Json(v)) => v,
            Some(ToolContent::Text(t)) => serde_json::from_str(&t).unwrap_or(Value::String(t)),
            _ => Value::Null,
        })
    }

    fn ticks(&mut self, count: u32) {
        for _ in 0..count {
            self.engine.tick();
        }
    }
}

fn planned(state: &Value) -> f64 {
    state["systems"][0]["planned_ms"].as_f64().unwrap()
}

#[test]
fn keep_the_physics_under_a_limit() {
    let mut game = Game::new();
    // Avant la partie, la limite se pose et la réponse prévient qu'elle attend.
    let early = game
        .call(
            "detail_settings",
            json!({ "game_ms": 50, "system": "physics", "ms": 40 }),
        )
        .unwrap();
    assert!(
        early["note"].as_str().unwrap().contains("partie"),
        "{early}"
    );
    for i in 0..12 {
        game.call(
            "soft_body",
            json!({ "shape": "ball", "size": [0.4, 0.4, 0.4], "young": 0.1,
                    "position": [f64::from(i % 4), 2.0, f64::from(i / 4)] }),
        )
        .unwrap();
    }
    game.ticks(5);
    let before = game.call("detail_state", json!({ "zones": true })).unwrap();
    assert_eq!(before["zones_total"], 12, "{before}");
    assert!(before["eased"].as_str().unwrap().starts_with("rien"));
    let middle = &before["zones"][0]["middle"];
    assert!(middle[1].as_f64().unwrap() > 0.5, "{before}");

    // Une limite atteignable : plus large que le calcul le plus grossier, sous le coût actuel.
    let limit = planned(&before) * 0.95;
    let answer = game
        .call(
            "detail_settings",
            json!({ "system": "physics", "ms": limit }),
        )
        .unwrap();
    assert!(planned(&answer) <= limit + 1e-3, "{answer}");
    let eased = answer["eased"][0].as_str().unwrap();
    assert!(
        eased.contains("objets mous") && eased.contains("erreur de"),
        "{eased}"
    );
    assert!(answer["summary"].as_str().unwrap().contains("physics sous"));

    assert_eq!(answer["missed"], json!([]));

    // Une limite impossible : la réponse le dit au lieu de faire semblant.
    let tight = game
        .call(
            "detail_settings",
            json!({ "system": "soft_bodies", "ms": 0.1 }),
        )
        .unwrap();
    let missed = tight["missed"][0].as_str().unwrap();
    assert!(missed.contains("au plus grossier"), "{missed}");
    game.call(
        "detail_settings",
        json!({ "system": "soft_bodies", "ms": 0 }),
    )
    .unwrap();

    // Le partage tient au tick suivant, puis « tout calculer » le lève.
    game.ticks(2);
    let state = game.call("detail_state", json!({})).unwrap();
    assert!(planned(&state) <= limit + 1e-3, "{state}");
    let full = game
        .call("detail_settings", json!({ "everything": true }))
        .unwrap();
    assert_eq!(full["systems"][0]["worst_error"], 0.0, "{full}");

    // Une famille inconnue : la réponse donne celles qui existent.
    let error = game
        .call("detail_settings", json!({ "system": "fluide", "ms": 1 }))
        .unwrap_err();
    assert!(
        error.contains("physics") && error.contains("soft_bodies"),
        "{error}"
    );
    assert_eq!(game.call("detail_show", json!({})).unwrap()["on"], true);
}
