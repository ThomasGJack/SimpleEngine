//! Phase 181 par MCP, sans réglage : « fais tomber ce personnage dans l'escalier et montre ses
//! muscles », et les sept chutes de référence. Captures avec `SE_SHOT_DIR=dossier`.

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

    /// Image d'un outil : sans GPU, sautée, sauf si `SE_REQUIRE_GPU=1`.
    fn shot(&mut self, name: &str, tool: &str, args: Value) {
        let Ok(dir) = std::env::var("SE_SHOT_DIR") else {
            return;
        };
        match self.call(tool, args) {
            Ok(reply) => {
                for c in reply {
                    if let ToolContent::Png(png) = c {
                        std::fs::create_dir_all(&dir).unwrap();
                        let path = PathBuf::from(&dir).join(format!("{name}.png"));
                        std::fs::write(path, png).unwrap();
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
        "se_phase181_{}_{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(assets.join("models")).unwrap();
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/models");
    std::fs::copy(
        source.join("personnage.glb"),
        assets.join("models/personnage.glb"),
    )
    .unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    se_nav::install_nav(&mut engine).unwrap();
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

fn sun(s: &mut Session) {
    s.create(json!({ "Name": "soleil",
        "DirectionalLight": { "direction": [-0.5, -1.0, -0.4], "intensity": 3.0 } }));
}

/// Un décibel ou un tick de plus change une chute : ces bornes sont celles de la phase.
fn near(got: &Value, wanted: &Value, part: f64, what: &str) {
    let (got, wanted) = (got.as_f64().unwrap(), wanted.as_f64().unwrap());
    println!(
        "  {what} : {got:.2} pour {wanted:.2} ({:+.0} %)",
        (got / wanted - 1.0) * 100.0
    );
    assert!(
        (got / wanted - 1.0).abs() <= part,
        "{what} : {got} pour {wanted}"
    );
}

#[test]
fn the_seven_falls_play_from_one_call() {
    for fall in se_anim::ReferenceFall::ALL {
        println!("{}", fall.id());
        let mut s = session();
        sun(&mut s);
        let started = s.ok("body_fall", json!({"fall": fall.id()}));
        let id = started["id"].as_u64().unwrap();
        let ticks = started["ticks"].as_u64().unwrap();
        for n in 0..4 {
            s.ok("step", json!({"n": ticks / 4}));
            let mut args = started["camera"].clone();
            args["width"] = json!(960);
            s.shot(&format!("{}_{n}", fall.id()), "screenshot", args);
        }
        let m = s.ok("body_measure", json!({"id": id}));
        let wanted = &started["reference"];
        near(
            &m["peak_pelvis_speed"],
            &wanted["pelvis_speed"],
            0.15,
            "bassin",
        );
        near(
            &m["peak_ground_force_n"],
            &wanted["ground_force_n"],
            0.30,
            "force",
        );
        println!("  chair : {} mm", m["peak_deformation_mm"]);
        assert!(m["peak_deformation_mm"].as_f64().unwrap() > 5.0);
    }
}
