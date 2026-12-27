//! Scène d'exemple des machines (phase 209) : moulin, scie, meule, grue, vérin et horloge, bâtie par
//! les outils MCP comme le ferait l'IA d'un débutant, et ses images.
//!
//! `cargo run -p client --example machines -- <dossier> [t1 t2…]` : une image par vue et par instant
//! (s). `SE_VUE=moulin` : une seule vue. `SE_ECRIRE=1` : récrit aussi `demos/moulin-et-grue`.

use std::path::Path;

use anyhow::{Context, Result, anyhow};
use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::TextureFilter;
use serde_json::{Value, json};

/// Nom de l'image, œil et point regardé.
type View = (&'static str, [f32; 3], [f32; 3]);

const VIEWS: [View; 7] = [
    ("ensemble", [6.0, 9.0, 24.0], [1.0, 2.0, 0.0]),
    ("moulin", [7.5, 3.2, 7.5], [2.0, 1.6, 0.5]),
    ("vent", [-7.0, 4.0, 6.0], [-13.0, 3.5, -5.0]),
    ("grue", [23.0, 6.0, 14.0], [17.0, 3.5, 2.0]),
    ("verin", [8.0, 1.8, 11.5], [6.2, 0.7, 9.0]),
    ("horloge", [0.8, 1.6, 11.2], [0.3, 1.0, 9.0]),
    ("engrenages", [-5.0, 1.6, 11.0], [-5.7, 1.0, 9.0]),
];

struct Ai<'a> {
    engine: &'a mut Engine,
    history: CommandHistory,
    run: RunState,
    assets: &'a Path,
}

impl Ai<'_> {
    fn call(&mut self, tool: &str, args: Value) -> Result<Value> {
        let mut log = McpLog::default();
        let (request, mut answer) = McpRequest::new("exemple", tool, args);
        let mut ctx = ToolContext {
            engine: self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut log,
            assets_root: self.assets,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        let content = answer.try_recv()?.map_err(|e| anyhow!("{tool} : {e}"))?;
        Ok(match content.into_iter().next() {
            Some(ToolContent::Json(v)) => v,
            Some(ToolContent::Text(t)) => serde_json::from_str(&t).unwrap_or(Value::String(t)),
            _ => Value::Null,
        })
    }

    fn block(
        &mut self,
        name: &str,
        at: [f32; 3],
        size: [f32; 3],
        color: [f32; 3],
        kilos: Option<f32>,
    ) -> Result<u64> {
        let mut c = json!({
            "Name": name,
            "Transform3d": {"translation": at, "scale": size},
            "Model3d": {"model": "@cube"},
            "Material3d": {"base_color": [color[0], color[1], color[2], 1.0], "roughness": 0.8},
            "Collider3d": {"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}, "friction": 0.8},
        });
        if let Some(kilos) = kilos {
            c["RigidBody3d"] = json!({});
            c["Collider3d"]["density"] = json!(kilos / size.iter().product::<f32>());
        }
        self.call("create_entity", json!({ "components": c }))?;
        se_command::existing_ids(&mut self.engine.world)
            .last()
            .map(|id| id.0)
            .context("objet non créé")
    }

    fn machine(&mut self, what: &str, at: [f32; 3], yaw: f32) -> Result<Value> {
        let made = self.call(
            "machine_create",
            json!({ "what": what, "position": at, "yaw": yaw }),
        )?;
        println!(
            "{} : {} pièces",
            made["machine"],
            made["parts"].as_array().map_or(0, Vec::len)
        );
        Ok(made)
    }

    fn build(&mut self) -> Result<()> {
        self.call(
            "create_entity",
            json!({"components": {"Name": "ciel", "Environment": {
                "time_of_day": 10.5, "weather": "clear", "wind": [6.0, 1.0], "season": "summer"
            }}}),
        )?;
        self.call(
            "create_entity",
            json!({"components": {"Name": "vue", "Transform3d": {"translation": [9, 5, 16]},
                "Camera3d": {"target": [3, 1.5, 0]}}}),
        )?;
        let grass = [0.16, 0.24, 0.08];
        self.block("pré", [0.0, -0.25, 0.0], [80.0, 0.5, 60.0], grass, None)?;
        self.machine(
            "un moulin à eau qui fait tourner une scie",
            [0.0, 0.0, 0.0],
            0.0,
        )?;
        self.machine("un moulin à vent et une meule", [-14.0, 0.0, -6.0], 0.0)?;
        let crane = self.machine("une grue", [16.0, 0.0, 2.0], 0.0)?;
        self.call("machine_set", crane["how"]["lever"]["args"].clone())?;
        self.machine("un vérin hydraulique", [6.0, 0.0, 9.0], 0.0)?;
        self.machine("une horloge", [0.0, 0.0, 9.0], 0.0)?;
        self.machine("un train d'engrenages", [-6.0, 0.0, 9.0], 0.0)?;
        Ok(())
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let folder = args
        .first()
        .context("usage : machines <dossier> [t1 t2…]")?;
    let times: Vec<f32> = args[1..]
        .iter()
        .map(|t| Ok(t.parse::<f32>()?))
        .collect::<Result<_>>()?;
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/moulin-et-grue/assets");
    let mut engine = Engine::new(20.0)?;
    se_physics::install_physics3d(&mut engine, se_physics::Physics3dConfig::default())?;
    se_rope::install_ropes(&mut engine);
    se_machine::install_machines(&mut engine);
    client::machine_view::install(&mut engine);
    let mut ai = Ai {
        engine: &mut engine,
        history: CommandHistory::default(),
        run: RunState { paused: true },
        assets: &assets,
    };
    ai.build()?;
    if std::env::var_os("SE_ECRIRE").is_some() {
        ai.call(
            "save_scene",
            json!({"path": "scenes/moulin.sescene", "confirm": true}),
        )?;
    }
    let mut capturer = Capturer::new(&assets, TextureFilter::Linear);
    std::fs::create_dir_all(folder)?;
    println!("{}", ai.call("machine_state", json!({}))?);
    let mut now = 0;
    for time in times {
        while now < (time * 20.0) as u32 {
            engine.tick();
            now += 1;
        }
        for (name, eye, look_at) in VIEWS {
            // `SE_VUE=moulin` : cette vue seulement, pour un film image par image.
            if std::env::var("SE_VUE").is_ok_and(|v| v != name) {
                continue;
            }
            let view = ScreenshotRequest {
                width: 1600,
                height: 900,
                center: None,
                view_height: None,
                eye: Some(eye),
                look_at: Some(look_at),
            };
            let png = capturer
                .capture(&mut engine, &view)
                .map_err(anyhow::Error::msg)?;
            let file = Path::new(folder).join(format!("{name}_{time}.png"));
            std::fs::write(&file, png).with_context(|| file.display().to_string())?;
        }
    }
    Ok(())
}
