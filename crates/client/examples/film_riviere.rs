//! Images de la phase 197 : une phrase donne la rivière, puis une crue, puis mille ans.
//! `cargo run --release -p client --example film_riviere -- DOSSIER [largeur] [graine] [images]` ;
//! `images` : une image par seconde de crue, pour un film.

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

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().context("dossier de sortie attendu")?);
    let wide = args.next().map_or(Ok(1280), |n| n.parse())?;
    let seed: u32 = args.next().map_or(Ok(3), |n| n.parse())?;
    let images: u32 = args.next().map_or(Ok(0), |n| n.parse())?;
    let mut s = Studio::new(&out, wide)?;
    let made = s.json("river_create", json!({ "seed": seed, "confirm": true }))?;
    s.json("set_time_of_day", json!({ "hour": 10.5 }))?;
    let (valley, bend) = (
        made["suggested_screenshots"][0].clone(),
        made["suggested_screenshots"][1].clone(),
    );
    // Des buissons sur la berge : la crue emporte ceux du bord.
    let at = &bend["look_at"];
    s.json(
        "create_entity",
        json!({ "name": "buissons", "components": {
            "Transform3d": { "translation": at },
            "Planting": { "area": [90, 90], "seed": 5, "plants": [
                { "species": "bush", "density": 0.05 }, { "species": "poppy", "density": 0.3 } ] },
        } }),
    )?;
    // Le temps que la rivière prenne son cours.
    s.play(20)?;
    s.shot("1-vallee", &valley)?;
    s.shot("2-virage-calme", &bend)?;
    s.json("river_flood", json!({ "strength": 6, "minutes": 1 }))?;
    for image in 0..images {
        s.play(1)?;
        s.shot(&format!("crue-{image:04}"), &bend)?;
    }
    s.play(45_u32.saturating_sub(images))?;
    s.shot("3-virage-crue", &bend)?;
    s.play(90)?;
    s.shot("4-virage-apres", &bend)?;
    println!("{:#}", s.json("river_check", json!({}))?["in_game"]);
    s.json("river_age", json!({ "years": 1000 }))?;
    // La rivière remplit son nouveau lit.
    s.play(60)?;
    s.shot("5-mille-ans", &valley)?;
    Ok(())
}
