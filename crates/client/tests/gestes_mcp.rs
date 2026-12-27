//! Phase 202 par MCP, sans réglage : « fais-lui traverser la rivière avec la caisse puis grimper
//! sur le toit ». Captures avec `SE_SHOT_DIR=dossier`, film avec `SE_FILM=1`.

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
    shot: u32,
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
        let text = reply.iter().find_map(|c| match c {
            ToolContent::Text(t) => serde_json::from_str::<Value>(t).ok(),
            _ => None,
        });
        text.unwrap_or(Value::Null)
    }

    fn create(&mut self, components: Value) -> u64 {
        self.ok("create_entity", json!({ "components": components }));
        let name = components["Name"].as_str().unwrap();
        let world = &mut self.engine.world;
        let mut q = world.query::<(&se_command::EntityId, &se_ecs::Name)>();
        q.iter(world).find(|(_, n)| n.0 == name).unwrap().0.0
    }

    /// Distance du buste au centre de l'objet porté.
    fn behind(&mut self, who: u64, item: u64) -> f32 {
        let world = &mut self.engine.world;
        let [who, item] =
            [who, item].map(|id| se_ecs::find_entity(world, se_command::EntityId(id)).unwrap());
        let torso = se_anim::torso_place(world, who).unwrap();
        let place = |e| *world.get::<se_ecs::Transform3d>(e).unwrap();
        let body = place(who);
        let bust = body.position() + (body.quat() * torso.at).as_dvec3();
        (place(item).position() - bust).length() as f32
    }

    /// Avance d'un tick et filme, si on le demande.
    fn tick(&mut self, who: u64) -> Value {
        self.ok("step", json!({ "n": 1 }));
        let state = self.ok("gesture_state", json!({ "id": who }));
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            let every = if std::env::var_os("SE_FILM").is_some() {
                2
            } else {
                20
            };
            if self.shot.is_multiple_of(every) {
                let x = state["position"][0].as_f64().unwrap();
                let args = json!({"width": 1280, "height": 720,
                    "eye": [x + 1.5, 2.6, 6.2], "look_at": [x + 0.6, 0.7, 0.0]});
                for c in self.call("screenshot", args).unwrap_or_default() {
                    if let ToolContent::Png(png) = c {
                        std::fs::create_dir_all(&dir).unwrap();
                        let name = format!("traversee_{:04}.png", self.shot / every);
                        std::fs::write(PathBuf::from(&dir).join(name), png).unwrap();
                    }
                }
            }
            self.shot += 1;
        }
        state
    }
}

fn session() -> Session {
    let assets = std::env::temp_dir().join(format!("se_phase202_{}", std::process::id()));
    std::fs::create_dir_all(assets.join("models")).unwrap();
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/models");
    let body = "corps_reference.glb";
    std::fs::copy(source.join(body), assets.join("models").join(body)).unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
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
        shot: 0,
    }
}

fn block(name: &str, at: [f32; 3], size: [f32; 3], tint: [f32; 4]) -> Value {
    json!({
        "Name": name,
        "Transform3d": {"translation": at, "scale": size},
        "Model3d": {"model": "@cube", "tint": tint},
        "Collider3d": {"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}}
    })
}

#[test]
fn across_the_river_with_the_crate_then_up_the_roof() {
    let mut s = session();
    s.create(json!({ "Name": "soleil",
        "DirectionalLight": { "direction": [-0.5, -1.0, -0.4], "intensity": 3.0 } }));
    let grass = [0.2, 0.32, 0.14, 1.0];
    s.create(block("rive", [-5.0, -2.0, 0.0], [10.0, 4.0, 12.0], grass));
    s.create(block(
        "fond",
        [3.0, -3.75, 0.0],
        [6.0, 0.5, 12.0],
        [0.3, 0.27, 0.2, 1.0],
    ));
    s.create(block("berge", [11.0, -2.0, 0.0], [10.0, 4.0, 12.0], grass));
    let hut = [0.5, 0.42, 0.34, 1.0];
    s.create(block("cabane", [10.5, 1.0, 0.0], [3.0, 2.0, 4.0], hut));
    s.ok(
        "liquid_surface",
        json!({"position": [3.0, -0.3, 0.0], "size": [6.0, 12.0], "depth": 3.2}),
    );
    let who = s.create(json!({
        "Name": "Alice",
        "Transform3d": {"translation": [-2.5, 0.0, 0.0], "rotation": [0, -90, 0]},
        "Model3d": {"model": "models/corps_reference.glb"},
    }));
    let mut crate_ = block(
        "caisse",
        [-1.8, 0.16, 0.0],
        [0.3, 0.3, 0.4],
        [0.5, 0.33, 0.16, 1.0],
    );
    crate_["Collider3d"]["density"] = json!(280.0);
    crate_["RigidBody3d"] = json!({});
    let load = s.create(crate_);
    s.ok("step", json!({ "n": 10 }));

    // « Fais-lui traverser la rivière avec la caisse puis grimper sur le toit. »
    s.ok("hand_lift", json!({"id": who, "item": load, "way": "back"}));
    let mut carried = false;
    for _ in 0..160 {
        s.ok("step", json!({ "n": 1 }));
        let hands = s.ok("hand_state", json!({ "id": who }));
        carried = hands["carries"]["stage"] == "carry";
        if carried {
            break;
        }
    }
    assert!(carried, "{}", s.ok("hand_state", json!({ "id": who })));
    s.ok(
        "gesture_travel",
        json!({"id": who, "to": [[7.5, 0.0, 0.0], [10.5, 2.0, 0.0]]}),
    );
    let body = se_ecs::find_entity(&mut s.engine.world, se_command::EntityId(who)).unwrap();
    let strides = s.engine.world.get::<se_anim::Stride>(body).is_some();
    assert!(strides, "il glisse au lieu de marcher");
    let mut does: Vec<String> = Vec::new();
    let mut state = Value::Null;
    let mut gap = (f32::MAX, 0.0_f32);
    for _ in 0..1200 {
        state = s.tick(who);
        let now = state["does"].as_str().unwrap().to_owned();
        let far = s.behind(who, load);
        gap = (gap.0.min(far), gap.1.max(far));
        if does.last() != Some(&now) {
            does.push(now);
        }
        if state["travel"]["status"] != "going" {
            break;
        }
    }
    println!("{does:?}\n{state}");
    assert_eq!(state["travel"]["arrived"], true, "{does:?} {state}");
    assert!(
        (state["load"].as_f64().unwrap() - 10.1).abs() < 0.2,
        "{state}"
    );
    assert!(state["travel"]["swum_seconds"].as_f64().unwrap() > 2.0);
    assert!(state["travel"]["climbed_seconds"].as_f64().unwrap() > 0.3);
    assert!(state["position"][1].as_f64().unwrap() > 1.95, "sur le toit");
    let hands = s.ok("hand_state", json!({ "id": who }));
    assert_eq!(
        hands["carries"]["item"], load,
        "la caisse a suivi : {hands}"
    );

    // La caisse suit le buste : contre les omoplates, à plat ventre comme debout.
    assert!(gap.1 - gap.0 < 0.02, "caisse décollée du dos : {gap:?}");

    // Tout s'annule, et une erreur dit quoi faire.
    let wrong = s.call("gesture_state", json!({ "id": load })).unwrap_err();
    assert!(wrong.contains("CharacterController"), "{wrong}");
}
