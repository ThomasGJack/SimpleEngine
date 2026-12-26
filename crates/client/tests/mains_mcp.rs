//! Phase 201 par MCP, sans réglage : « prends la tasse par l'anse et donne-la à l'autre
//! personnage », un verre plein porté sur cinq mètres. Captures avec `SE_SHOT_DIR=dossier`.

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

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
    assets: PathBuf,
}

impl Session {
    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let assets = self.assets.clone();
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

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        let reply = self
            .call(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"));
        reply
            .iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => serde_json::from_str::<Value>(t).ok(),
                _ => None,
            })
            .unwrap_or(Value::Null)
    }

    /// Capture : sans GPU, sautée, sauf si `SE_REQUIRE_GPU=1`.
    fn shot(&mut self, name: &str, eye: [f32; 3], look_at: [f32; 3]) {
        let Ok(dir) = std::env::var("SE_SHOT_DIR") else {
            return;
        };
        let args = json!({"width": 1280, "height": 720, "eye": eye, "look_at": look_at});
        match self.call("screenshot", args) {
            Ok(reply) => {
                for c in reply {
                    if let ToolContent::Png(png) = c {
                        std::fs::create_dir_all(&dir).unwrap();
                        std::fs::write(PathBuf::from(&dir).join(format!("{name}.png")), png)
                            .unwrap();
                    }
                }
            }
            Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("capture ignorée (pas de GPU) : {e}");
            }
            Err(e) => panic!("GPU requis : {e}"),
        }
    }

    fn create(&mut self, components: Value) -> u64 {
        self.ok("create_entity", json!({ "components": components }));
        let name = components["Name"].as_str().unwrap().to_owned();
        self.id_of(&name)
    }

    fn id_of(&mut self, name: &str) -> u64 {
        let world = &mut self.engine.world;
        let mut q = world.query::<(&se_command::EntityId, &se_ecs::Name)>();
        q.iter(world).find(|(_, n)| n.0 == name).unwrap().0.0
    }

    fn component(&mut self, id: u64, name: &str) -> Value {
        let e = se_command::entity_by_id(&mut self.engine.world, se_command::EntityId(id)).unwrap();
        self.engine
            .registry
            .get(&self.engine.world, e, name)
            .unwrap()
            .unwrap_or(Value::Null)
    }
}

fn session() -> Session {
    let assets = std::env::temp_dir().join(format!(
        "se_phase201_{}_{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(assets.join("models")).unwrap();
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/models");
    std::fs::copy(
        source.join("corps_reference.glb"),
        assets.join("models/corps_reference.glb"),
    )
    .unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    se_nav::install_nav(&mut engine).unwrap();
    se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
    se_liquid::install_liquids(&mut engine);
    se_anim::install_anim(&mut engine, assets.clone(), true).unwrap();
    Session {
        engine,
        history: CommandHistory::default(),
        run: RunState { paused: true },
        log: McpLog::default(),
        capturer: Capturer::new(assets.clone(), TextureFilter::Linear),
        assets,
    }
}

fn person(name: &str, at: [f32; 3], yaw: f32) -> Value {
    json!({
        "Name": name,
        "Transform3d": {"translation": at, "rotation": [0, yaw, 0]},
        "Model3d": {"model": "models/corps_reference.glb"},
        "Allure": {},
    })
}

fn block(name: &str, at: [f32; 3], size: [f32; 3], tint: [f32; 4]) -> Value {
    json!({
        "Name": name,
        "Transform3d": {"translation": at, "scale": size},
        "Model3d": {"model": "@cube", "tint": tint},
        "Collider3d": {"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}}
    })
}

fn room(s: &mut Session) {
    s.create(json!({ "Name": "soleil",
        "DirectionalLight": { "direction": [-0.5, -1.0, -0.4], "intensity": 3.0 } }));
    s.create(block(
        "sol",
        [0.0, -0.05, 0.0],
        [20.0, 0.1, 20.0],
        [0.35, 0.37, 0.36, 1.0],
    ));
}

fn what(state: &Value) -> Vec<String> {
    state["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["what"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn take_the_mug_by_its_handle_and_give_it() {
    let mut s = session();
    room(&mut s);
    s.create(block(
        "table",
        [0.35, 0.4, -0.5],
        [0.7, 0.8, 0.45],
        [0.45, 0.28, 0.14, 1.0],
    ));
    let alice = s.create(person("Alice", [0.0, 0.0, 0.0], 0.0));
    let bob = s.create(person("Bob", [-0.75, 0.0, -0.75], -135.0));
    let list = s.ok("hand_objects", json!({}));
    assert_eq!(list["objects"].as_array().unwrap().len(), 30);
    let made = s.ok(
        "hand_objects",
        json!({"names": ["mug"], "position": [0.2, 0.8, -0.38], "yaw": -20}),
    );
    let mug = made["objects"][0]["id"].as_u64().unwrap();

    // « Prends la tasse par l'anse et donne-la à l'autre personnage. »
    s.ok("hand_take", json!({"id": alice, "item": mug}));
    s.ok("hand_give", json!({"id": alice, "to": bob}));
    let mut owners: Vec<Value> = Vec::new();
    for i in 0..170 {
        s.ok("step", json!({"n": 1}));
        let owner = s.component(mug, "Parent")["id"].clone();
        if owners.last() != Some(&owner) {
            owners.push(owner);
        }
        if i % 2 == 0 && std::env::var_os("SE_FILM").is_some() {
            s.shot(
                &format!("film_{i:03}"),
                [1.0, 1.65, -1.3],
                [-0.12, 1.05, -0.35],
            );
        }
        if i % 12 == 0 {
            s.shot(
                &format!("tasse_{i:03}"),
                [1.0, 1.65, -1.3],
                [-0.12, 1.05, -0.35],
            );
        }
    }
    let state = s.ok("hand_state", json!({"id": alice}));
    assert_eq!(what(&state), ["taken"], "{state}");
    assert_eq!(state["events"][0]["detail"], "small_wrap", "{state}");
    let state = s.ok("hand_state", json!({"id": bob}));
    assert_eq!(what(&state), ["given"], "{state}");
    assert_eq!(owners, [Value::Null, json!(alice), json!(bob)]);
    let up = s.component(mug, "Transform3d")["rotation"].clone();
    assert!(up[0].as_f64().unwrap().abs() < 8.0, "{up}");

    // Les erreurs guident.
    let e = s
        .call("hand_objects", json!({"names": ["enclume"]}))
        .unwrap_err();
    assert!(e.contains("marteau"), "{e}");
    let e = s
        .call("hand_take", json!({"id": mug, "item": bob}))
        .unwrap_err();
    assert!(e.contains("mains"), "{e}");
    let _ = std::fs::remove_dir_all(&s.assets);
}

#[test]
fn thirty_objects_in_hand() {
    if std::env::var_os("SE_SHOT_DIR").is_none() {
        return;
    }
    let mut s = session();
    room(&mut s);
    let list = s.ok("hand_objects", json!({}));
    let names: Vec<String> = list["objects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["name"].as_str().unwrap().to_owned())
        .collect();
    for (i, name) in names.iter().enumerate() {
        let x = i as f32 * 1.5 - 9.0;
        let who = s.create(person(name, [x, 0.0, 0.0], 0.0));
        s.create(block(
            &format!("table {i}"),
            [x, 0.4, -0.55],
            [0.8, 0.8, 0.45],
            [0.45, 0.28, 0.14, 1.0],
        ));
        let made = s.ok(
            "hand_objects",
            json!({"names": [name], "position": [x + 0.2, 0.801, -0.42]}),
        );
        let item = made["objects"][0]["id"].as_u64().unwrap();
        s.ok("hand_take", json!({"id": who, "item": item}));
    }
    s.ok("step", json!({"n": 80}));
    for (i, name) in names.iter().enumerate() {
        let x = i as f32 * 1.5 - 9.0;
        s.shot(
            &format!("objet_{i:02}_{}", name.replace([' ', '\''], "_")),
            [x - 0.35, 1.5, -0.95],
            [x + 0.2, 1.15, -0.35],
        );
    }
    let _ = std::fs::remove_dir_all(&s.assets);
}
