//! Phase 170 par MCP : une fusée, une station, un vol complet et des passagers, chacun en un appel.
//! Captures avec `SE_SHOT_DIR=dossier`.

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
}

fn session() -> Session {
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    se_space::install_space(&mut engine).unwrap();
    se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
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
        "Model3d": {"model": "models/personnage.glb"},
        "Allure": {},
    })
}

fn vec3(v: &Value) -> [f32; 3] {
    let v: Vec<f64> = serde_json::from_value(v.clone()).unwrap();
    [v[0] as f32, v[1] as f32, v[2] as f32]
}

fn plus(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

impl Session {
    fn ship(&mut self, id: u64) -> Value {
        self.ok("space_state", json!({ "id": id }))["ships"][0].clone()
    }

    fn at(&mut self, id: u64) -> [f32; 3] {
        let e = se_command::entity_by_id(&mut self.engine.world, se_command::EntityId(id)).unwrap();
        let t = self.engine.world.get::<se_ecs::Transform3d>(e).unwrap();
        t.position().as_vec3().to_array()
    }

    /// Avance jusqu'à ce que `done` soit vrai ; le vaisseau ne doit jamais être en difficulté.
    fn fly_until(&mut self, id: u64, done: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..400 {
            self.ok("step", json!({ "n": 200 }));
            let state = self.ship(id);
            assert!(state["destroyed"].is_null(), "{state}");
            assert!(state["computer"]["trouble"].is_null(), "{state}");
            if done(&state) {
                return state;
            }
        }
        panic!("trop long : {}", self.ship(id));
    }
}

fn sky(s: &mut Session, hour: f32) {
    s.create(json!({ "Name": "ciel", "Environment": { "time_of_day": hour }, "LivingSky": {} }));
}

#[test]
fn a_whole_trip_by_mcp() {
    let mut s = session();
    s.ok("space_system", json!({ "preset": "petite", "warp": 4 }));
    let orbit = json!({ "altitude": 20_000, "ahead": 60 });
    let hub = s.ok("space_ship", json!({ "kind": "station", "orbit": orbit }))["id"]
        .as_u64()
        .unwrap();
    let rocket = s.ok(
        "space_ship",
        json!({ "kind": "rocket", "position": [0, 0, 0] }),
    )["id"]
        .as_u64()
        .unwrap();
    let pilot = s.create(person("pilote", [3.0, 0.0, 3.0], 0.0));
    s.ok("space_board", json!({ "id": pilot, "ship": rocket }));
    s.ok(
        "space_fly",
        json!({ "id": rocket, "goal": "dock", "target": hub }),
    );
    s.fly_until(rocket, |r| !r["docked_to"].is_null());
    let aboard = s.ship(rocket)["cabin"]["aboard"].clone();
    assert_eq!(aboard[0]["id"].as_u64(), Some(pilot), "{aboard}");
    s.ok("space_fly", json!({ "id": rocket, "goal": "undock" }));
    s.ok("space_fly", json!({ "id": rocket, "goal": "land" }));
    s.fly_until(rocket, |r| r["landed"] == true);
    // De retour au pas de tir, pas à l'autre bout de la planète.
    let back = s.at(rocket);
    assert!(back[0].hypot(back[2]) < 100.0, "{back:?}");
    // Le pilote redescend au pied de sa fusée.
    s.ok("space_board", json!({ "id": pilot }));
    let (man, ship) = (s.at(pilot), s.at(rocket));
    let gap = glam::Vec3::from(man).distance(glam::Vec3::from(ship));
    assert!(gap < 15.0, "{man:?} {ship:?}");
}

#[test]
fn a_pilot_at_the_helm_by_mcp() {
    let mut s = session();
    let ship = s.ok("space_ship", json!({ "kind": "shuttle" }))["id"]
        .as_u64()
        .unwrap();
    let pilot = s.create(person("Ada", [6.0, 0.0, 0.0], 0.0));
    let keys = |keys: Value| json!({ "id": ship, "keys": keys });
    let alone = s.call("space_fly", keys(json!(["push"]))).unwrap_err();
    assert!(alone.contains("space_board"), "{alone}");
    s.ok(
        "space_board",
        json!({ "id": pilot, "ship": ship, "pilot": true }),
    );
    assert_eq!(s.ship(ship)["helm"]["name"], "Ada");
    s.ok("space_fly", keys(json!(["push"])));
    s.ok("step", json!({ "n": 40 }));
    assert_eq!(s.ship(ship)["helm"]["keys"], json!(["push"]));
    s.ok("space_fly", keys(json!(["back"])));
    s.fly_until(ship, |r| r["landed"] == true);
    s.ok("space_board", json!({ "id": pilot, "pilot": false }));
    assert!(s.ship(ship)["helm"].is_null());
    s.ok("undo", json!({}));
    assert_eq!(s.ship(ship)["helm"]["name"], "Ada");
}

#[test]
fn views_from_the_ground_to_space() {
    let mut s = session();
    sky(&mut s, 10.0);
    s.create(json!({ "Name": "sol",
        "Transform3d": { "translation": [0, -0.5, 0], "scale": [4000, 1, 4000] },
        "Model3d": { "model": "@cube", "tint": [0.35, 0.42, 0.25, 1.0] } }));
    let rocket = s.ok(
        "space_ship",
        json!({ "kind": "rocket", "position": [0, 0, 0] }),
    )["id"]
        .as_u64()
        .unwrap();
    s.create(person("pilote", [6.0, 0.0, 14.0], 200.0));
    s.ok("step", json!({ "n": 2 }));
    s.shot("pas-de-tir", [45.0, 4.0, 85.0], [0.0, 27.0, 0.0]);

    let station = s.ok(
        "space_ship",
        json!({ "kind": "station", "orbit": { "altitude": 400_000 } }),
    )["id"]
        .as_u64()
        .unwrap();
    let guest = s.create(person("invite", [2.0, 0.0, 14.0], 200.0));
    s.ok("space_board", json!({ "id": guest, "ship": station }));
    s.ok("step", json!({ "n": 20 }));
    let at = s.at(station);
    s.shot(
        "station",
        plus(at, [26.0, 14.0, 30.0]),
        plus(at, [0.0, -6.0, 0.0]),
    );
    s.shot(
        "terre",
        plus(at, [0.0, 40.0, 0.0]),
        plus(at, [300.0, -110.0, 0.0]),
    );
    let state = s.ship(station);
    println!("{state}");
    let center = vec3(&state["cabin"]["center"]);
    let door = vec3(&state["cabin"]["door"]);
    let feet = plus(center, door);
    s.shot(
        "a-bord",
        plus(feet, [0.9, 1.7, 0.9]),
        plus(feet, [-0.6, 1.1, -1.2]),
    );
    s.ok("space_fly", json!({ "id": rocket, "goal": "orbit" }));
    for (name, ticks) in [
        ("decollage", 160),
        ("montee", 1400),
        ("bord-de-l-espace", 2000),
    ] {
        s.ok("step", json!({ "n": ticks }));
        let at = s.at(rocket);
        s.shot(
            name,
            plus(at, [30.0, 4.0, 45.0]),
            plus(at, [0.0, -14.0, 0.0]),
        );
        println!("{name} : {}", s.ship(rocket)["altitude"]);
    }
}
