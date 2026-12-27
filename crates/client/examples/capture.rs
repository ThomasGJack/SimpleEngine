//! Capture PNG d'une scène, sans fenêtre (même rendu que l'outil MCP `screenshot`).
//!
//! `cargo run -p client --example capture -- assets/scenes/donjon_2d.sescene sortie.png [largeur hauteur] [ticks]`
//!
//! `ticks` avance la logique avant la capture (météo, animations).

use anyhow::{Context, Result};
use client::capture::Capturer;
use client::view::find_asset_root;
use se_core::Engine;
use se_mcp::ScreenshotRequest;
use se_render::TextureFilter;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let scene = args
        .first()
        .context("usage : capture <scène.sescene> <sortie.png> [largeur hauteur] [ticks]")?;
    let output = args.get(1).map_or("capture.png", String::as_str);
    let width = args.get(2).and_then(|v| v.parse().ok()).unwrap_or(1280);
    let height = args.get(3).and_then(|v| v.parse().ok()).unwrap_or(720);
    let ticks: u64 = args.get(4).and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut engine = Engine::new(20.0)?;
    se_physics::register_physics3d_components(&mut engine.registry)?;
    se_liquid::install_liquids(&mut engine);
    se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
    engine.load_scene(scene)?;
    engine.run_ticks(ticks);
    let mut capturer = Capturer::new(
        find_asset_root(std::path::Path::new(scene)),
        TextureFilter::Nearest,
    );
    let png = capturer
        .capture(
            &mut engine,
            &ScreenshotRequest {
                width,
                height,
                center: None,
                view_height: None,
                eye: None,
                look_at: None,
            },
        )
        .map_err(anyhow::Error::msg)?;
    std::fs::write(output, png).with_context(|| format!("écriture de « {output} »"))?;
    println!("capture écrite : {output} ({width}×{height})");
    Ok(())
}
