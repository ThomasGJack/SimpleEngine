//! Ouverture d'un projet 3D dans l'éditeur : image la plus longue (la fenêtre ne répond pas
//! pendant ce temps), temps avant que toute la scène soit montrée, mémoire.
//!
//! `cargo run --release -p editor --example banc_ouverture -- demos/dernier-virage
//! [--bloquant] [--cache dossier] [--capture image.png]`
//!
//! `--bloquant` : chaque image attend toute la scène, comme avant les modèles lus à côté.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use editor::headless::HeadlessEditor;
use editor::state::EditorState;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| {
        let at = args.iter().position(|a| a == name)?;
        args.get(at + 1).map(PathBuf::from)
    };
    let project = args.first().context("projet attendu")?;
    se_render::set_prepared_cache_dir(value("--cache"));
    let dir = std::env::temp_dir().join(format!("se_banc_ouverture_{}", std::process::id()));
    let mut state = EditorState::new(&dir, dir.join("mcp.toml"))?;
    state.recent_file = dir.join("projets.json");
    let file = client::game::project_file(std::path::Path::new(project))?;
    let error = |e: String| anyhow!(e);
    state.open_project(&file).map_err(|e| anyhow!("{e}"))?;
    let mut editor = HeadlessEditor::new(state, (1600, 900)).context("éditeur")?;
    editor.ui.welcome.open = false;
    if !args.iter().any(|a| a == "--bloquant") {
        editor.load_beside_window();
    }
    let start = Instant::now();
    let mut longest = Duration::ZERO;
    let mut frames = 0_u32;
    let mut first = None;
    loop {
        let at = Instant::now();
        editor.frame().map_err(error)?;
        longest = longest.max(at.elapsed());
        frames += 1;
        first.get_or_insert(at.elapsed());
        if editor.viewport.coming().is_none() {
            break;
        }
    }
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    println!(
        "{} objets montrés en {:.0} ms, {frames} images ; première {:.0} ms, la plus longue {:.0} ms",
        editor.viewport.last_models.len(),
        ms(start.elapsed()),
        ms(first.unwrap_or_default()),
        ms(longest),
    );
    if let Some(three) = editor.viewport.renderer_3d() {
        let memory = three.model_memory();
        let mega = |bytes: u64| bytes / 1_000_000;
        println!(
            "modèles : {} Mo en mémoire vive, {} Mo sur la carte graphique",
            mega(memory.iter().map(|m| m.ram).sum()),
            mega(memory.iter().map(|m| m.video).sum())
        );
    }
    if let Some(path) = value("--capture") {
        editor.frames(30).map_err(error)?;
        editor.save_screenshot(&path).map_err(error)?;
    }
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}
