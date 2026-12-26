//! Film de la phase 176 : le break de la piste d'essais entre dans la neige, puis dans le sable.
//! `cargo run --release -p client --example film_sols -- DOSSIER [largeur] [images]` écrit une
//! image PNG par soixantième de seconde ; `ffmpeg` les assemble.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::TextureFilter;
use serde_json::{Value, json};

/// Où la scène gare la voiture (Z).
const START: f64 = 128.0;

struct Studio {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
    root: PathBuf,
}

impl Studio {
    fn new() -> Result<Self> {
        let mut engine = Engine::new(60.0)?;
        se_physics::register_physics_components(&mut engine.registry)?;
        se_physics::register_physics3d_components(&mut engine.registry)?;
        se_script::register_script_component(&mut engine.registry)?;
        se_grains::install_loose_ground(&mut engine);
        se_physics::install_physics3d(&mut engine, se_physics::Physics3dConfig::default())?;
        se_vehicle::install(&mut engine)?;
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/piste-essais/assets");
        Ok(Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Linear),
            root,
        })
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>> {
        let (request, rx) = McpRequest::new("film", tool, args);
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, req: &ScreenshotRequest| capturer.capture(engine, req);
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
        rx.blocking_recv()?.map_err(|e| anyhow!("{tool} : {e}"))
    }

    fn json(&mut self, tool: &str, args: Value) -> Result<Value> {
        let reply = self.call(tool, args)?;
        let value = reply.into_iter().find_map(|c| match c {
            ToolContent::Json(v) => Some(v),
            ToolContent::Text(t) => serde_json::from_str(&t).ok(),
            ToolContent::Png(_) => None,
        });
        Ok(value.unwrap_or_default())
    }

    fn shot(&mut self, to: &Path, wide: u32, eye: [f64; 3], at: [f64; 3]) -> Result<()> {
        let args = json!({ "width": wide, "height": wide * 9 / 16, "eye": eye, "look_at": at });
        let reply = self.call("screenshot", args)?;
        let png = reply.into_iter().find_map(|c| match c {
            ToolContent::Png(bytes) => Some(bytes),
            _ => None,
        });
        Ok(std::fs::write(to, png.context("aucune image")?)?)
    }
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().context("dossier de sortie attendu")?);
    let wide = args.next().map_or(Ok(1920), |n| n.parse())?;
    let images: u32 = args.next().map_or(Ok(300), |n| n.parse())?;
    for (soil, depth, hour) in [("snow", 0.45, 9.5), ("sand", 0.3, 10.0)] {
        film(&out.join(soil), (soil, depth, hour), wide, images)?;
    }
    Ok(())
}

fn film(out: &Path, (soil, depth, hour): (&str, f64, f64), wide: u32, images: u32) -> Result<()> {
    std::fs::create_dir_all(out)?;
    let mut s = Studio::new()?;
    s.json("load_scene", json!({ "path": "scenes/piste.sescene" }))?;
    s.json("set_time_of_day", json!({ "hour": hour }))?;
    // Vers la droite de la voiture garée, l'aire est libre sur plus de cent mètres.
    s.json(
        "loose_ground",
        json!({ "position": [38, 0, START], "size": [44, 16], "depth": depth, "soil": soil, "cell": 0.05 }),
    )?;
    let car = s.json("vehicle_status", json!({}))?["vehicles"][0]["id"].clone();
    // La scène la gare au point mort, en boîte manuelle.
    s.json(
        "set_component",
        json!({ "id": car, "component": "VehicleEquipment", "value": { "engine": true } }),
    )?;
    let mut found = s.engine.world.query::<&mut se_vehicle::VehicleState>();
    for mut state in found.iter_mut(&mut s.engine.world) {
        state.yaw = -std::f32::consts::FRAC_PI_2;
    }
    s.json("vehicle_drive", json!({ "id": car, "throttle": 1 }))?;
    // Jusqu'au bord, à une trentaine de km/h.
    let mut x = 0.0;
    for _ in 0..600 {
        s.call("step", json!({ "n": 1 }))?;
        let state = s.json("vehicle_status", json!({ "id": car }))?;
        x = state["position"][0].as_f64().context("voiture perdue")?;
        if x > 13.0 {
            break;
        }
    }
    for image in 0..images {
        s.call("step", json!({ "n": 1 }))?;
        let state = s.json("vehicle_status", json!({ "id": car }))?;
        let now = state["position"][0].as_f64().context("voiture perdue")?;
        x += (now - x) * 0.2;
        // De l'avant droit jusqu'à l'arrière, en montant : les ornières se voient à la fin.
        let share = f64::from(image) / f64::from(images.max(2) - 1);
        let turned = share * share * (3.0 - 2.0 * share);
        let angle = 0.75 - 1.9 * turned;
        let (far, high) = (5.0 + 1.2 * turned, 1.1 + 1.5 * turned);
        let eye = [x + 0.4 + far * angle.sin(), high, START + far * angle.cos()];
        s.shot(
            &out.join(format!("{image:04}.png")),
            wide,
            eye,
            [x + 0.2, 0.5, START],
        )?;
    }
    println!("{soil} : {images} images dans {}", out.display());
    Ok(())
}
