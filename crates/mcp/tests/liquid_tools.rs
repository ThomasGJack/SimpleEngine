//! Écoulement complet d'un liquide versé, créé et lu par MCP.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::EntityId;
use se_liquid::LiquidDetail;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

const RATE: f64 = 2e-5;

fn call(engine: &mut Engine, tool: &str, args: Value) -> Value {
    call_in(engine, &std::env::temp_dir(), tool, args).unwrap()
}

fn call_error(engine: &mut Engine, tool: &str, args: Value) -> String {
    call_in(engine, &std::env::temp_dir(), tool, args).unwrap_err()
}

fn call_in(engine: &mut Engine, assets: &Path, tool: &str, args: Value) -> Result<Value, String> {
    let (request, rx) = McpRequest::new("test", tool, args);
    let mut ctx = ToolContext {
        engine,
        history: &mut CommandHistory::default(),
        run: &mut RunState::default(),
        log: &mut McpLog::default(),
        assets_root: assets,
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

/// « Verse du miel sur la table puis inonde la rue » : deux appels sans réglage donnent la scène,
/// chaque liquide garde son calcul, et le coût par image se lit.
#[test]
fn honey_on_the_table_then_the_street_floods() {
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics_components(&mut engine.registry).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    se_liquid::install_liquids(&mut engine);
    se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
    engine.world.insert_resource(LiquidDetail::Full {
        cells: 6000,
        live: false,
    });
    let fixed = |at: [f32; 3], half: [f32; 3]| {
        json!({ "components": {
            "Transform3d": { "translation": at },
            "RigidBody3d": { "kind": "fixed" },
            "Collider3d": { "shape": { "box": { "half_extents": half } } } } })
    };
    call(
        &mut engine,
        "create_entity",
        fixed([0.0, -0.5, 0.0], [15.0, 0.5, 15.0]),
    );
    call(
        &mut engine,
        "create_entity",
        fixed([0.0, 0.375, 0.0], [0.6, 0.375, 0.4]),
    );
    run(&mut engine, 1);
    call(
        &mut engine,
        "liquid_pour",
        json!({ "position": [0.0, 0.78, 0.0], "liters": 0.3, "liquid": "miel" }),
    );
    run(&mut engine, 10);
    call(
        &mut engine,
        "liquid_pour",
        json!({ "position": [4.0, 0.0, 4.0], "liters": 4000 }),
    );
    run(&mut engine, 10);
    let state = call(&mut engine, "liquid_state", json!({}));
    println!("{state}");
    let honey = &state["drops"][0];
    assert_eq!(honey["liquid"], "honey");
    assert!((honey["liters"].as_f64().unwrap() / 0.3 - 1.0).abs() < 0.02);
    let water = (state["flows"].as_array().unwrap().iter())
        .find(|f| f["liquid"] == "water")
        .expect("l'eau de la rue");
    let cubic = water["cubic_meters"].as_f64().unwrap();
    assert!((cubic / 4.0 - 1.0).abs() < 0.001, "{cubic}");
    assert!(state["cost"]["ms_per_image_at_60_fps"].as_f64().unwrap() > 0.0);
    assert_eq!(state["cost"]["pours"], 1);
}

/// « Verse du miel », « de l'eau », « de la lave » : l'endroit et le nom suffisent, le filet tombe
/// et reste entier.
#[test]
fn a_name_and_a_place_are_enough_to_pour() {
    for liquid in ["miel", "eau", "lave"] {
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
            json!({ "position": [0.0, 0.3, 0.0], "liquid": liquid }),
        );
        run(&mut engine, 30);
        let state = call(&mut engine, "liquid_state", json!({}));
        println!("{liquid} : {} {}", state["drops"], state["cost"]);
        let drops = &state["drops"][0];
        // Un trou d'un centimètre de rayon à 0,4 m/s, pendant une seconde et demie.
        let poured = std::f64::consts::PI * 1e-4 * 0.4 * 1.5 * 1000.0;
        let liters = drops["liters"].as_f64().unwrap();
        assert!((liters / poured - 1.0).abs() < 0.08, "{liquid} : {liters}");
        assert!(drops["full_flow"]["cells"].as_u64().unwrap() > 50);
    }
}

/// Dans l'éditeur en pause : du miel, puis de l'eau juste à côté. Chacun garde sa place.
#[test]
fn two_liquids_are_poured_side_by_side_while_paused() {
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
    // Le sol est relevé une fois, puis tout s'arrête.
    run(&mut engine, 1);
    for (x, liquid) in [(-0.2, "miel"), (0.2, "eau")] {
        call(
            &mut engine,
            "liquid_pour",
            json!({ "position": [x, 0.05, 0.0], "liters": 0.05, "radius": 0.03, "liquid": liquid }),
        );
    }
    run(&mut engine, 5);
    let state = call(&mut engine, "liquid_state", json!({}));
    let mut found: Vec<&str> = (state["drops"].as_array().unwrap().iter())
        .map(|d| d["liquid"].as_str().unwrap())
        .collect();
    found.sort_unstable();
    assert_eq!(found, ["honey", "water"], "{state}");
}

fn seaside() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    se_liquid::install_liquids(&mut engine);
    se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
    engine
}

/// « Mets une tempête et vérifie la mer ».
#[test]
fn a_storm_is_asked_by_its_wind_and_checked_against_the_laws() {
    let mut engine = seaside();
    let made = call(&mut engine, "sea_create", json!({ "wind": 20 }));
    let id = made["id"].as_u64().unwrap();
    run(&mut engine, 2);
    let seen = call(&mut engine, "sea_check", json!({ "id": id }));
    assert_eq!(seen["all_ok"], json!(true), "{seen}");
    let height = seen["height"].as_f64().unwrap();
    assert!((height - 9.0).abs() < 0.9, "{seen}");
    // Sans écran, le tableau reste, et la raison est dite.
    assert!(
        seen["image"].as_str().unwrap().contains("capture"),
        "{seen}"
    );
    // Le même outil calme la mer, sans hauteur à régler.
    call(&mut engine, "sea_create", json!({ "id": id, "wind": 5 }));
    run(&mut engine, 2);
    let calm = call(&mut engine, "sea_check", json!({ "image": false }));
    assert!(calm["height"].as_f64().unwrap() < 1.0, "{calm}");
    let refused = call_error(&mut engine, "sea_create", json!({ "wave_height": 3 }));
    assert!(refused.contains("wave_height"), "{refused}");
}

/// « Une plage avec du vent ».
#[test]
fn a_beach_with_wind_breaks_its_waves() {
    let mut engine = seaside();
    let folder = std::env::temp_dir().join(format!("se-plage-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    se_terrain::install_terrain_solids(&mut engine, &folder).unwrap();
    let made = call_in(&mut engine, &folder, "sea_create", json!({ "beach": true })).unwrap();
    run(&mut engine, 3);
    let seen = call(
        &mut engine,
        "sea_check",
        json!({ "image": false, "points": [[-200, 0, 0], [60, 0, 0]] }),
    );
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(made["height"].as_f64().unwrap() > 1.0, "{made}");
    let shore = &seen["shore"];
    let slope = shore["slope"].as_f64().unwrap();
    assert!((slope - 0.05).abs() < 0.015, "{seen}");
    // Nombre d'Iribarren de 0,3 : sur cette pente, des vagues courtes moussent sans s'enrouler.
    assert_eq!(shore["breaker"], "glissant", "{seen}");
    assert_eq!(seen["all_ok"], json!(true), "{seen}");
    let depth = |i: usize| seen["points"][i]["depth"].as_f64().unwrap();
    assert!((depth(0) - 10.0).abs() < 2.5 && depth(1) < 0.0, "{seen}");
}

/// L'eau plate d'un terrain, au niveau d'une vraie mer, cacherait le creux de ses vagues.
#[test]
fn a_sea_replaces_the_flat_water_of_a_terrain() {
    let folder = std::env::temp_dir().join(format!("se-eau-plate-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let flat_water = |engine: &mut Engine| {
        let world = &mut engine.world;
        let mut names = world.query::<&se_ecs::Name>();
        names.iter(world).filter(|n| n.0.ends_with("/ eau")).count()
    };
    let mut engine = seaside();
    call_in(&mut engine, &folder, "sea_create", json!({ "beach": true })).unwrap();
    assert_eq!(flat_water(&mut engine), 0, "plage créée avec sa mer");

    // Un terrain cuit d'abord, la mer ensuite.
    let mut engine = seaside();
    let recipe = json!({ "size": [256, 256], "resolution": 2, "base_height": 4, "water_level": 0,
        "features": [{ "type": "coast", "side": "west", "width": 128, "slope": 0.1 }] });
    let path = "terrains/cote.seterrain";
    call_in(
        &mut engine,
        &folder,
        "terrain_create",
        json!({ "path": path, "recipe": recipe }),
    )
    .unwrap();
    call_in(
        &mut engine,
        &folder,
        "terrain_bake",
        json!({ "path": path }),
    )
    .unwrap();
    assert_eq!(flat_water(&mut engine), 1);
    let made = call_in(&mut engine, &folder, "sea_create", json!({})).unwrap();
    assert_eq!(flat_water(&mut engine), 0, "{made}");
    assert_eq!(
        made["flat_water_removed"].as_array().map(Vec::len),
        Some(1),
        "{made}"
    );
    // Recuire n'y remet pas d'eau plate.
    call_in(
        &mut engine,
        &folder,
        "terrain_bake",
        json!({ "path": path, "confirm": true }),
    )
    .unwrap();
    assert_eq!(flat_water(&mut engine), 0);
    std::fs::remove_dir_all(&folder).unwrap();
}
