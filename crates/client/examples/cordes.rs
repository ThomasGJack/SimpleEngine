//! Scène d'exemple des cordes et du pont suspendu (phase 205), bâtie par les outils MCP comme le
//! ferait l'IA d'un débutant, et ses images.
//!
//! `cargo run -p client --example cordes -- <dossier> [t1 t2…]` : une image par vue et par instant
//! (s). `SE_ECRIRE=1` : récrit aussi `demos/pont-suspendu`.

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

const VIEWS: [View; 6] = [
    ("pont", [-46.0, 16.0, 34.0], [2.0, 9.0, 0.0]),
    ("tablier", [-34.0, 12.2, 1.2], [0.0, 11.5, 0.0]),
    ("grue", [-43.0, 14.0, 23.5], [-49.0, 12.6, 14.0]),
    ("chaine", [-35.4, 12.3, 9.6], [-36.0, 11.9, 7.5]),
    ("torons", [-36.25, 12.35, 8.15], [-36.25, 12.2, 7.5]),
    ("poteau", [-38.4, 11.9, 9.4], [-39.0, 11.0, 7.6]),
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

    fn build(&mut self) -> Result<()> {
        self.call(
            "create_entity",
            json!({"components": {"Name": "ciel", "Environment": {
                "time_of_day": 16.5, "weather": "clear", "wind": [3.0, 1.0], "season": "summer"
            }}}),
        )?;
        self.call(
            "create_entity",
            json!({"components": {"Name": "vue", "Transform3d": {"translation": [-46, 16, 34]},
                "Camera3d": {"target": [2, 9, 0]}}}),
        )?;
        let (grass, rock) = ([0.12, 0.2, 0.06], [0.28, 0.25, 0.21]);
        for side in [-1.0, 1.0] {
            self.block(
                "rive",
                [side * 55.0, 9.75, 0.0],
                [50.0, 0.5, 80.0],
                grass,
                None,
            )?;
            self.block(
                "falaise",
                [side * 55.0, -0.5, 0.0],
                [50.0, 20.0, 80.0],
                rock,
                None,
            )?;
            self.block(
                "route",
                [side * 55.0, 9.76, 0.0],
                [50.0, 0.5, 7.0],
                [0.1; 3],
                None,
            )?;
        }
        self.block("fond", [0.0, -10.75, 0.0], [160.0, 0.5, 80.0], rock, None)?;
        self.call(
            "create_entity",
            json!({"components": {"Name": "rivière", "Transform3d": {"translation": [0, -8, 0]},
                "Water": {"size": [60, 80]}}}),
        )?;
        let bridge = self.call(
            "bridge_create",
            json!({"from": [-30, 10, 0], "to": [30, 10, 0]}),
        )?;
        println!(
            "{}",
            serde_json::to_string_pretty(&bridge["cars_of_1500_kg"])?
        );
        println!("{}", self.call("bridge_load", json!({}))?["answer"]);
        for (x, z, color) in [
            (-3.0, -1.7, [0.5, 0.03, 0.02]),
            (4.0, 1.7, [0.03, 0.1, 0.35]),
        ] {
            self.block(
                "voiture",
                [x, 10.6, z],
                [4.2, 1.0, 1.8],
                color,
                Some(1500.0),
            )?;
        }
        // « Attache la caisse à la grue avec un câble. »
        let crane = self.call(
            "mechanism_create",
            json!({"kind": "crane", "position": [-54, 10, 14], "height": 9, "reach": 9}),
        )?;
        let hook = crane["hook"].as_u64().context("grue sans crochet")?;
        let place = self.call("get_component", json!({"id": hook, "name": "Transform3d"}))?;
        let [x, z] = [0, 2].map(|k| place["translation"][k].as_f64().unwrap_or(0.0) as f32);
        let wood = [0.4, 0.24, 0.11];
        let crate_id = self.block("caisse", [x, 11.6, z], [1.2; 3], wood, Some(400.0))?;
        self.call(
            "rope_create",
            json!({"from_id": hook, "to_id": crate_id, "kind": "steel_cable", "diameter": 0.02}),
        )?;
        // Portique : une chaîne et un sandow qui portent chacun un bloc.
        let steel = [0.2, 0.21, 0.23];
        self.block(
            "portique",
            [-36.0, 13.0, 7.5],
            [3.0, 0.15, 0.15],
            steel,
            None,
        )?;
        for x in [-37.5, -34.5] {
            self.block("portique", [x, 11.5, 7.5], [0.15, 3.0, 0.15], steel, None)?;
        }
        for (x, kind, diameter, kilos) in [
            (-36.6, "chain", 0.02, 60.0),
            (-35.9, "rope", 0.03, 30.0),
            (-35.3, "bungee", 0.014, 6.0),
        ] {
            let load = self.block("bloc", [x, 11.2, 7.5], [0.3; 3], steel, Some(kilos))?;
            self.call(
                "rope_create",
                json!({"from": [x, 12.92, 7.5], "to_id": load, "kind": kind, "diameter": diameter}),
            )?;
        }
        // Une corde enroulée trois fois autour d'un poteau, ses deux bouts par terre.
        self.block("poteau", [-39.0, 11.0, 7.6], [0.2, 2.0, 0.2], wood, None)?;
        let mut path: Vec<Value> = (0..=24)
            .map(|i| {
                let a = std::f32::consts::TAU * i as f32 / 8.0;
                json!([
                    -39.0 + 0.17 * a.cos(),
                    11.0 + 0.0045 * i as f32,
                    7.6 + 0.17 * a.sin()
                ])
            })
            .collect();
        path.push(json!([-38.8, 10.1, 9.2]));
        self.call(
            "rope_create",
            json!({"from": [-38.83, 10.05, 5.5], "to": [-37.9, 10.05, 10.0], "path": path,
                "diameter": 0.03}),
        )?;
        Ok(())
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let folder = args.first().context("usage : cordes <dossier> [t1 t2…]")?;
    let times: Vec<f32> = args[1..]
        .iter()
        .map(|t| Ok(t.parse::<f32>()?))
        .collect::<Result<_>>()?;
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/pont-suspendu/assets");
    let mut engine = Engine::new(20.0)?;
    se_physics::install_physics3d(&mut engine, se_physics::Physics3dConfig::default())?;
    se_rope::install_ropes(&mut engine);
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
            json!({"path": "scenes/pont.sescene", "confirm": true}),
        )?;
    }
    let mut capturer = Capturer::new(&assets, TextureFilter::Linear);
    std::fs::create_dir_all(folder)?;
    println!("{}", ai.call("rope_state", json!({}))?);
    let mut now = 0;
    for time in times {
        while now < (time * 20.0) as u32 {
            engine.tick();
            now += 1;
        }
        for (name, eye, look_at) in VIEWS {
            let view = ScreenshotRequest {
                width: 1600,
                height: 900,
                center: None,
                view_height: None,
                eye: Some(eye.into()),
                look_at: Some(look_at.into()),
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
