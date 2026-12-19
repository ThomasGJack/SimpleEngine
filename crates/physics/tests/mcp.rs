//! La physique se pilote entièrement par MCP : l'IA crée un sol et une caisse avec
//! `create_entity`, avance avec `step`, lit le résultat avec `get_component`, et peut annuler.

#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;

use se_command::{CommandHistory, existing_ids};
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

fn call(
    engine: &mut Engine,
    history: &mut CommandHistory,
    run: &mut RunState,
    tool: &str,
    args: Value,
) -> Result<Value, String> {
    let mut log = McpLog::default();
    let (request, mut rx) = McpRequest::new("ia", tool, args);
    let mut ctx = ToolContext {
        engine,
        history,
        run,
        log: &mut log,
        assets_root: Path::new("."),
        screenshot: None,
        asset_server: None,
    };
    handle_request(&mut ctx, request);
    let reply = rx.try_recv().unwrap()?;
    Ok(match reply.into_iter().next() {
        Some(ToolContent::Json(v)) => v,
        Some(ToolContent::Text(t)) => serde_json::from_str(&t).unwrap_or(Value::String(t)),
        _ => Value::Null,
    })
}

#[test]
fn ai_builds_and_runs_physics_through_mcp() {
    let mut engine = common::engine();
    let mut history = CommandHistory::default();
    let mut run = RunState { paused: true };

    call(
        &mut engine,
        &mut history,
        &mut run,
        "create_entity",
        json!({"components": {
            "Name": "sol",
            "Transform": {"translation": [0, -0.5]},
            "Collider": {"shape": {"box": {"half_extents": [10, 0.5]}}}
        }}),
    )
    .unwrap();
    call(
        &mut engine,
        &mut history,
        &mut run,
        "create_entity",
        json!({"components": {
            "Name": "caisse",
            "Transform": {"translation": [0, 5]},
            "RigidBody": {},
            "Collider": {"shape": {"box": {"half_extents": [0.5, 0.5]}}, "restitution": 0.1}
        }}),
    )
    .unwrap();
    let ids = existing_ids(&mut engine.world);
    let caisse = *ids.last().unwrap();

    call(
        &mut engine,
        &mut history,
        &mut run,
        "step",
        json!({"n": 60}),
    )
    .unwrap();
    let t = call(
        &mut engine,
        &mut history,
        &mut run,
        "get_component",
        json!({"id": caisse.0, "name": "Transform"}),
    )
    .unwrap();
    let text = t.to_string();
    let y: f64 = t
        .pointer("/value/translation/1")
        .or_else(|| t.pointer("/translation/1"))
        .and_then(Value::as_f64)
        .unwrap_or_else(|| panic!("réponse inattendue : {text}"));
    assert!(
        (y - 0.5).abs() < 0.05,
        "la caisse repose sur le sol : {text}"
    );

    // Donner une vitesse via set_component : la physique l'applique.
    call(
        &mut engine,
        &mut history,
        &mut run,
        "set_component",
        json!({
            "id": caisse.0, "name": "RigidBody", "value": {"velocity": [0, 8]}
        }),
    )
    .unwrap();
    call(&mut engine, &mut history, &mut run, "step", json!({"n": 4})).unwrap();
    let t = call(
        &mut engine,
        &mut history,
        &mut run,
        "get_component",
        json!({"id": caisse.0, "name": "Transform"}),
    )
    .unwrap();
    let y2 = t
        .pointer("/value/translation/1")
        .or_else(|| t.pointer("/translation/1"))
        .and_then(Value::as_f64)
        .unwrap();
    assert!(y2 > 1.5, "la caisse a sauté : {t}");

    // Erreur lisible pour l'IA.
    let err = call(
        &mut engine,
        &mut history,
        &mut run,
        "create_entity",
        json!({"components": {
            "Transform": {"translation": [0, 0]},
            "Collider": {"shape": {"triangle": {}}}
        }}),
    )
    .unwrap_err();
    assert!(err.contains("Collider"), "{err}");
}
