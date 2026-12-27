//! Images de la phase 198 : dix phrases, dix pays de roche, vus à 5 m, 100 m et 5 km.
//! `cargo run --release -p client --example film_roches -- DOSSIER [largeur] [numéros…]`.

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

struct Studio {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
    root: PathBuf,
    out: PathBuf,
    wide: u32,
}

impl Studio {
    fn new(out: &Path, wide: u32) -> Result<Self> {
        let root = out.join("assets");
        std::fs::create_dir_all(&root)?;
        let mut engine = Engine::new(20.0)?;
        se_physics::register_physics_components(&mut engine.registry)?;
        se_physics::register_physics3d_components(&mut engine.registry)?;
        se_terrain::install_terrain_solids(&mut engine, root.clone())?;
        se_liquid::install_liquids(&mut engine);
        engine.add_fixed_systems(se_seasons::seasons_system);
        se_physics::install_physics3d(&mut engine, se_physics::Physics3dConfig::default())?;
        Ok(Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Linear),
            root,
            out: out.to_owned(),
            wide,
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

    fn shot(&mut self, name: &str, view: &Value) -> Result<()> {
        let args = json!({
            "width": self.wide, "height": self.wide * 9 / 16,
            "eye": view["eye"], "look_at": view["look_at"],
        });
        let reply = self.call("screenshot", args)?;
        let png = reply.into_iter().find_map(|c| match c {
            ToolContent::Png(bytes) => Some(bytes),
            _ => None,
        });
        let to = self.out.join(format!("{name}.png"));
        std::fs::write(&to, png.context("aucune image")?)?;
        println!("{}", to.display());
        Ok(())
    }

    fn play(&mut self, seconds: u32) -> Result<()> {
        for _ in 0..seconds {
            self.call("step", json!({ "n": 20 }))?;
        }
        Ok(())
    }
}

/// Les dix phrases du critère de la phase.
const SENTENCES: [&str; 10] = [
    "falaise de calcaire sur la mer",
    "orgues de basalte",
    "éboulis sous un sommet de granite",
    "un canyon de grès dans le désert",
    "des dunes de sable",
    "une vallée de montagne avec une falaise en strates",
    "des buttes de grès dans le désert",
    "des dômes de granite",
    "une falaise de craie sur la mer",
    "des montagnes enneigées de schiste",
];

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().context("dossier de sortie attendu")?);
    let wide = args.next().map_or(Ok(1280), |n| n.parse())?;
    let only: Vec<usize> = args.map(|n| n.parse()).collect::<Result<_, _>>()?;
    for (k, sentence) in SENTENCES.iter().enumerate() {
        if !only.is_empty() && !only.contains(&k) {
            continue;
        }
        let mut s = Studio::new(&out, wide)?;
        s.json("set_time_of_day", json!({ "hour": 10.0 }))?;
        let made = s.json(
            "rock_create",
            json!({ "description": sentence, "confirm": true }),
        )?;
        println!("« {sentence} » : {} s, {:#}", made["seconds"], made["rock"]);
        s.json("set_render_quality", json!({ "quality": "high" }))?;
        s.play(1)?;
        for (n, view) in made["suggested_screenshots"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            s.shot(
                &format!("{k:02}-{}", ["pres", "moyen", "loin"][n.min(2)]),
                view,
            )?;
        }
        println!(
            "{:#}",
            s.json("rock_check", json!({}))?["blocks_that_moved"]
        );
    }
    Ok(())
}
