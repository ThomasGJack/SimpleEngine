//! Ouverture d'un projet 3D dans l'éditeur : image la plus longue (la fenêtre ne répond pas
//! pendant ce temps), temps avant que toute la scène soit montrée, mémoire.
//!
//! `cargo run --release -p editor --example banc_ouverture -- demos/dernier-virage
//! [--bloquant] [--cache dossier | --neuf] [--capture image.png] [--film debut]`
//!
//! `--bloquant` : chaque image attend toute la scène, comme avant les modèles lus à côté.
//! `--neuf` : cache vide, comme au tout premier lancement. `--film` : une image de la fenêtre toutes
//! les 100 ms, `debut-<instant en millisecondes>.jpg` (les enregistrer ne compte pas).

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
    let dir = std::env::temp_dir().join(format!("se_banc_ouverture_{}", std::process::id()));
    let new = (args.iter().any(|a| a == "--neuf")).then(|| dir.join("cache"));
    se_render::set_prepared_cache_dir(value("--cache").or(new));
    let film = value("--film");
    if let Some(dir) = film.as_deref().and_then(std::path::Path::parent) {
        std::fs::create_dir_all(dir)?;
    }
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
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    let start = Instant::now();
    let (mut filming, mut filmed) = (Duration::ZERO, Duration::ZERO);
    let mut longest = Duration::ZERO;
    let mut frames = 0_u32;
    let mut first = None;
    // Une scène ajoute des objets à ses premières images : elle est ouverte après trois images sans
    // modèle en route.
    let mut quiet = 0;
    loop {
        let at = Instant::now();
        editor.frame().map_err(error)?;
        editor.wait_gpu().map_err(error)?;
        longest = longest.max(at.elapsed());
        if at.elapsed() > Duration::from_millis(200) {
            let times = editor.times;
            println!(
                "image {frames} : {:.0} ms (logique {:.0}, vue {:.0}, interface {:.0}) ; modèles {:?}",
                ms(at.elapsed()),
                ms(times.update),
                ms(times.viewport),
                ms(times.interface),
                editor.viewport.coming()
            );
        }
        frames += 1;
        // La cadence d'un écran : sans elle, les images vides prendraient un cœur aux chargements.
        std::thread::sleep(Duration::from_millis(16).saturating_sub(at.elapsed()));
        first.get_or_insert(at.elapsed());
        quiet = match editor.viewport.coming() {
            None => quiet + 1,
            Some(_) => 0,
        };
        let whole = quiet == 3;
        let now = start.elapsed() - filming;
        if let Some(film) = &film
            && (frames == 1 || whole || now - filmed >= Duration::from_millis(100))
        {
            let at = Instant::now();
            let path = format!("{}-{:06}.jpg", film.display(), now.as_millis());
            let shot = editor.screenshot().map_err(error)?;
            let rgba =
                image::RgbaImage::from_raw(shot.width(), shot.height(), shot.rgba().to_vec())
                    .context("image de la fenêtre")?;
            image::DynamicImage::ImageRgba8(rgba).to_rgb8().save(path)?;
            filmed = now;
            filming += at.elapsed();
        }
        if whole {
            break;
        }
    }
    let spent = start.elapsed() - filming;
    println!(
        "{} objets montrés en {:.0} ms, {frames} images ; première {:.0} ms, la plus longue {:.0} ms",
        editor.viewport.last_models.len(),
        ms(spent),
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
        if args.iter().any(|a| a == "--detail") {
            let mut memory = memory;
            memory.sort_by_key(|m| std::cmp::Reverse(m.video));
            for m in memory.iter().take(12) {
                println!("  {:?}", m);
            }
        }
    }
    if let Some(path) = value("--capture") {
        editor.frames(30).map_err(error)?;
        editor.save_screenshot(&path).map_err(error)?;
    }
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}
