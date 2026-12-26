//! Critère MCP de la phase 189 : « mets-lui un t-shirt ample et une veste, et fais-le courir »
//! donne la scène, vérifiée par une capture. Sans carte graphique : le rendu est ignoré, sauf si
//! `SE_REQUIRE_GPU=1`. `SE_SHOT_DIR=dossier` enregistre la capture.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use client::clothes_view::LivingClothes;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::TextureFilter;
use serde_json::{Value, json};

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Option<Capturer>,
    root: PathBuf,
}

impl Session {
    fn new() -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics_components(&mut engine.registry).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_liquid::install_liquids(&mut engine);
        se_wind::install_wind(&mut engine);
        se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
        se_character::register_character_components(&mut engine.registry).unwrap();
        se_nav::install_nav(&mut engine).unwrap();
        se_detail::install_detail(&mut engine);
        let root = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets"));
        se_anim::install_anim(&mut engine, root.clone(), true).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: None,
            root,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let capturer = &mut self.capturer;
        let mut capture = |engine: &mut Engine, req: &ScreenshotRequest| match capturer {
            Some(c) => c.capture(engine, req),
            None => Err("pas de GPU".to_owned()),
        };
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

    fn json(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
            .into_iter()
            .find_map(|c| match c {
                ToolContent::Json(v) => Some(v),
                ToolContent::Text(t) => serde_json::from_str(&t).ok(),
                ToolContent::Png(_) => None,
            })
            .unwrap()
    }

    fn create(&mut self, components: Value) -> u64 {
        self.json("create_entity", json!({ "components": components }))["id"]
            .as_u64()
            .unwrap()
    }

    fn step(&mut self, ticks: u32) {
        self.call("step", json!({ "n": ticks })).unwrap();
    }
}

#[test]
fn a_loose_tshirt_a_jacket_and_he_runs() {
    let mut s = Session::new();
    s.create(json!({
        "Transform3d": { "translation": [0, 0, 0], "scale": [40, 1, 40] },
        "Model3d": { "model": "@plan", "tint": [0.16, 0.18, 0.15, 1] }
    }));
    let id = s.create(json!({
        "Transform3d": { "translation": [0, 0, 0], "rotation": [0, 200, 0] },
        "Model3d": { "model": "models/corps_reference.glb" }
    }));
    s.json("set_wind", json!({ "beaufort": 3, "from": "ouest" }));
    s.json(
        "clothes_dress",
        json!({ "id": id, "pieces": [{ "garment": "tshirt", "ease": 1.6 }, "veste", "short"] }),
    );
    s.json(
        "set_component",
        json!({ "id": id, "name": "Animator", "value": { "clip": "course" } }),
    );
    s.step(20);
    let state = s.json("clothes_state", json!({ "id": id }));
    let worn: Vec<&str> = (state["pieces"].as_array().unwrap().iter())
        .map(|p| p["garment"].as_str().unwrap())
        .collect();
    assert_eq!(worn, ["short", "tshirt", "veste"], "{state}");
    assert!(state["screen"].is_null(), "{state}");

    s.capturer = Some(Capturer::new(s.root.clone(), TextureFilter::Linear));
    let view = json!({ "width": 480, "height": 480, "eye": [0, 1.4, 3], "look_at": [0, 1, 0] });
    let png = match s.call("screenshot", view) {
        Ok(contents) => contents.into_iter().find_map(|c| match c {
            ToolContent::Png(bytes) => Some(bytes),
            _ => None,
        }),
        Err(e) => {
            assert!(
                std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"),
                "GPU requis (SE_REQUIRE_GPU=1) : {e}"
            );
            eprintln!("rendu ignoré : {e}");
            return;
        }
    };
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(PathBuf::from(dir).join("vetements189.png"), png.unwrap()).unwrap();
    }
    let state = s.json("clothes_state", json!({ "id": id }));
    assert_eq!(state["screen"]["state"], "simule", "{state}");

    // Le tissu suit le coureur : entre les genoux et le cou, autour de lui.
    let world = &mut s.engine.world;
    let entity = se_command::entity_by_id(world, se_command::EntityId(id)).unwrap();
    let clothes = world.remove_non_send::<LivingClothes>().unwrap();
    let gpu = s.capturer.as_ref().unwrap().gpu().unwrap();
    let pieces = clothes.positions(gpu, entity).unwrap().unwrap();
    assert_eq!(pieces.len(), 3);
    for p in pieces.iter().flatten() {
        let aside = p.x.hypot(p.z);
        assert!(p.y > 0.4 && p.y < 1.75 && aside < 0.95, "{p}");
    }
    // Une veste remplacée, puis tout ôté : annulable, sans reste.
    s.json("clothes_remove", json!({ "id": id }));
    let error = s.call("clothes_state", json!({ "id": id })).unwrap_err();
    assert!(error.contains("ne porte pas"), "{error}");
}

/// Un corps arrêté dans l'air calme : ses vêtements se posent, puis ne coûtent plus rien. Un pas,
/// et ils repartent.
#[test]
fn clothes_at_rest_fall_asleep_and_wake_up() {
    let mut s = Session::new();
    let id = s.create(json!({
        "Transform3d": { "translation": [0, 0, 0] },
        "Model3d": { "model": "models/corps_reference.glb" }
    }));
    s.json(
        "clothes_dress",
        json!({ "id": id, "pieces": ["tshirt", "short"] }),
    );
    s.capturer = Some(Capturer::new(s.root.clone(), TextureFilter::Linear));
    let view = json!({ "width": 64, "height": 64, "eye": [0, 1.4, 3], "look_at": [0, 1, 0] });
    let mut state = String::new();
    for _ in 0..200 {
        s.step(1);
        if let Err(e) = s.call("screenshot", view.clone()) {
            assert!(
                std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"),
                "GPU requis (SE_REQUIRE_GPU=1) : {e}"
            );
            eprintln!("rendu ignoré : {e}");
            return;
        }
        let seen = s.json("clothes_state", json!({ "id": id }));
        state = seen["screen"].to_string();
        if seen["screen"]["state"] == "dort" {
            break;
        }
    }
    assert!(state.contains("dort"), "{state}");
    s.step(1);
    s.call("screenshot", view.clone()).unwrap();
    let clothes = s.engine.world.get_non_send::<LivingClothes>().unwrap();
    // Une carte sans horodatage ne dit rien.
    assert_eq!(clothes.gpu_ms().unwrap_or(0.0), 0.0);
    s.json(
        "set_component",
        json!({ "id": id, "name": "Transform3d", "value": { "translation": [0.2, 0, 0] } }),
    );
    s.step(1);
    s.call("screenshot", view).unwrap();
    let seen = s.json("clothes_state", json!({ "id": id }));
    assert_eq!(seen["screen"]["state"], "simule", "{seen}");
}
