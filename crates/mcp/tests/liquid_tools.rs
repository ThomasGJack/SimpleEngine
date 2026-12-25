//! Écoulement complet d'un liquide versé, créé et lu par MCP.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::EntityId;
use se_liquid::LiquidDetail;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

const RATE: f64 = 2e-5;

fn call(engine: &mut Engine, tool: &str, args: Value) -> Value {
    let (request, rx) = McpRequest::new("test", tool, args);
    let mut ctx = ToolContext {
        engine,
        history: &mut CommandHistory::default(),
        run: &mut RunState::default(),
        log: &mut McpLog::default(),
        assets_root: &std::env::temp_dir(),
        screenshot: None,
        asset_server: None,
    };
    handle_request(&mut ctx, request);
    let content = rx.blocking_recv().unwrap().unwrap();
    match content.into_iter().next() {
        Some(ToolContent::Json(v)) => v,
        Some(ToolContent::Text(t)) => serde_json::from_str(&t).unwrap_or(Value::String(t)),
        _ => Value::Null,
    }
}

fn run(engine: &mut Engine, ticks: u32) {
    for _ in 0..ticks {
        engine.tick();
    }
}

/// Du miel à `celsius` versé une seconde et demie : son étendue (m), et la partie.
fn poured(celsius: f64) -> (f32, Engine, u64) {
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics_components(&mut engine.registry).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    se_liquid::install_liquids(&mut engine);
    se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
    engine.world.insert_resource(LiquidDetail::Full {
        cells: 6000,
        live: false,
    });
    call(
        &mut engine,
        "create_entity",
        json!({ "components": {
            "Transform3d": { "translation": [0.0, -0.5, 0.0], "scale": [4.0, 1.0, 4.0] },
            "RigidBody3d": { "kind": "fixed" },
            "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } } } }),
    );
    call(
        &mut engine,
        "liquid_source",
        json!({ "position": [0.0, 0.08, 0.0], "liters_per_second": RATE * 1000.0, "radius": 0.006,
                "jet": [0.0, -0.18, 0.0], "liquid": "honey", "celsius": celsius }),
    );
    run(&mut engine, 30);
    let mut drops = engine.world.query::<(&EntityId, &se_liquid::LiquidDrops)>();
    let (id, drops) = drops.iter(&engine.world).next().unwrap();
    let (_, shown, _) = drops.flowing_skin(0.0).expect("écoulement complet");
    let skin = &shown.skin;
    let wide = (skin.points.iter())
        .map(|p| p.at.x.hypot(p.at.z))
        .fold(0.0, f32::max);
    let id = id.0;
    (wide, engine, id)
}

/// Un miel tiède s'étale plus qu'un miel froid ; le volume versé est exact, le coût se lit, et
/// repasser en gouttes ne perd rien.
#[test]
fn warm_honey_spreads_more_and_nothing_is_lost() {
    let (cold, _, _) = poured(10.0);
    let (warm, mut engine, id) = poured(40.0);
    println!("miel : {cold:.4} m à 10 °C, {warm:.4} m à 40 °C");
    assert!(warm > 1.15 * cold);
    let liters = |engine: &mut Engine| {
        let state = call(engine, "liquid_state", json!({ "id": id }));
        let drops = state["drops"][0].clone();
        (drops["liters"].as_f64().unwrap(), drops)
    };
    let (full, state) = liters(&mut engine);
    println!("{state}");
    assert!((full / (RATE * 1000.0 * 1.5) - 1.0).abs() < 0.08, "{full}");
    assert!(state["full_flow"]["cells"].as_u64().unwrap() > 100);
    call(
        &mut engine,
        "liquid_source",
        json!({ "id": id, "open": false }),
    );
    run(&mut engine, 2);
    let (before, _) = liters(&mut engine);
    engine.world.insert_resource(LiquidDetail::Drops);
    run(&mut engine, 2);
    let (after, state) = liters(&mut engine);
    assert!(state.get("full_flow").is_none());
    assert!((after / before - 1.0).abs() < 0.02, "{before} puis {after}");
}
