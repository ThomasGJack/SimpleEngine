//! Phase 193 : photos de personnages créés d'une phrase, par les outils MCP d'un débutant
//! (`figure_create`, puis `photo_capture`).
//!
//! `cargo run --release -p client --example photos -- [--out dossier] [--size L H]
//! [--quality ultra] [--hour 16.5] [--face degrés] [--turn degrés] [--away m] [--aperture f/2.8] "une phrase" "une autre"…`

use std::path::PathBuf;

use anyhow::{Context, Result, anyhow};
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
    root: PathBuf,
}

impl Session {
    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>> {
        let (request, answer) = McpRequest::new("ia", tool, args);
        let assets = self.root.clone();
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
        answer
            .blocking_recv()
            .context("pas de réponse")?
            .map_err(|e| anyhow!("{tool} : {e}"))
    }
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let (mut out, mut size) = ("photos".to_owned(), (720u32, 900u32));
    let (mut quality, mut hour) = ("ultra".to_owned(), "16.5".to_owned());
    // Le visage regarde vers `face` (0 : vers +Z), l'appareil est `turn` plus loin.
    let (mut face, mut turn, mut away) = (205.0f64, 20.0f64, 1.5f64);
    let mut aperture = "f/2.8".to_owned();
    let mut texts = Vec::new();
    while let Some(a) = args.next() {
        let mut next = || args.next().with_context(|| format!("valeur après {a}"));
        match a.as_str() {
            "--out" => out = next()?,
            "--size" => size = (next()?.parse()?, next()?.parse()?),
            "--quality" => quality = next()?,
            "--hour" => hour = next()?,
            "--face" => face = next()?.parse()?,
            "--aperture" => aperture = next()?,
            "--turn" => turn = next()?.parse()?,
            "--away" => away = next()?.parse()?,
            _ => texts.push(a),
        }
    }
    std::fs::create_dir_all(&out)?;
    let root = PathBuf::from("assets");
    let mut capturer = None;
    for (k, text) in texts.iter().enumerate() {
        let mut s = Session {
            engine: Engine::new(20.0)?,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: capturer
                .take()
                .unwrap_or_else(|| Capturer::new(root.clone(), TextureFilter::Linear)),
            root: root.clone(),
        };
        s.call(
            "load_scene",
            json!({ "path": "scenes/lumiere/exterieur_soleil.sescene" }),
        )?;
        s.call("set_render_quality", json!({ "quality": quality }))?;
        s.call(
            "set_render_effect",
            json!({ "effect": "light_scale", "settings": "real" }),
        )?;
        let made = s.call(
            "figure_create",
            json!({ "description": text, "seed": k, "name": "modele", "position": [2.5, 0, 2] }),
        )?;
        let id = made
            .iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => serde_json::from_str::<Value>(t).ok()?["id"].as_u64(),
                _ => None,
            })
            .context("identifiant du personnage")?;
        s.call(
            "set_component",
            json!({
                "id": id, "name": "Transform3d",
                "value": { "translation": [2.5, 0, 2], "rotation": [0, face, 0] },
            }),
        )?;
        // Hauteur du visage, selon la taille tirée pour ce personnage.
        let tall = s
            .call("get_component", json!({ "id": id, "name": "Character" }))?
            .iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => {
                    let read: Value = serde_json::from_str(t).ok()?;
                    let own = read.get("value").unwrap_or(&read);
                    own.pointer("/proportions/taille")?.as_f64()
                }
                _ => None,
            })
            .unwrap_or(1.0);
        let hour: Value = hour.parse::<f64>().map_or(json!(hour), |h| json!(h));
        let angle = (face + turn).to_radians();
        let eye = [
            2.5 + angle.sin() * away,
            1.68 * tall,
            2.0 + angle.cos() * away,
        ];
        let reply = s.call(
            "photo_capture",
            json!({
                "look": "portrait", "focal": 85, "aperture": aperture, "focus": away - 0.09,
                "eye": eye, "look_at": [2.5, 1.66 * tall, 2], "hour": hour,
                "width": size.0, "height": size.1,
            }),
        )?;
        for content in reply {
            match content {
                ToolContent::Png(png) => std::fs::write(format!("{out}/{k}.png"), png)?,
                ToolContent::Text(words) => println!("{k} : {words}"),
                _ => {}
            }
        }
        capturer = Some(s.capturer);
    }
    Ok(())
}
