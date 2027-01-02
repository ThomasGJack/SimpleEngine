//! Film du jeu et de l'éditeur ensemble, à 60 images par seconde : la partie tourne, on déplace un
//! objet dans l'éditeur, et le jeu change aussitôt.
//!
//! `cargo run --release -p editor --example tournage_editeur -- DOSSIER [images]` écrit
//! `DOSSIER/editeur/0000.png` (fenêtre de l'éditeur) et `DOSSIER/jeu/0000.png` (caméra du jeu).
//! `FILM_QUALITY=low` et `FILM_SCALE=0.3` font un essai rapide.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use client::capture::Capturer;
use editor::headless::HeadlessEditor;
use editor::state::EditorState;
use egui::{PointerButton, Pos2};
use se_ecs::Transform3d;
use se_render::{ScreenshotRequest, TextureFilter};

struct Film {
    editor: HeadlessEditor,
    game: Capturer,
    out: PathBuf,
    size: (u32, u32),
    /// Une image écrite sur ce nombre (essai rapide).
    every: u32,
    images: u32,
    pointer: Pos2,
}

fn said(e: String) -> anyhow::Error {
    anyhow!(e)
}

impl Film {
    /// Une image du film pour une image de l'éditeur : la souris avance du même pas.
    fn roll(&mut self, to: Pos2, count: u32) -> Result<()> {
        let from = self.pointer;
        for i in 1..=count {
            let t = i as f32 / count as f32;
            self.pointer = from.lerp(to, t * t * (3.0 - 2.0 * t));
            self.editor.move_to(self.pointer).map_err(said)?;
            self.keep()?;
        }
        Ok(())
    }

    fn keep(&mut self) -> Result<()> {
        let image = self.images;
        self.images += 1;
        if !image.is_multiple_of(self.every) {
            return Ok(());
        }
        let name = format!("{:04}.png", image / self.every);
        let picture = self.editor.screenshot().map_err(said)?;
        let (w, h) = (picture.width(), picture.height());
        let mut pixels = picture.rgba().to_vec();
        arrow(&mut pixels, w, self.pointer);
        let picture = se_render::ImageData::from_rgba(w, h, pixels)?;
        std::fs::write(self.out.join("editeur").join(&name), picture.to_png()?)?;
        let ask = ScreenshotRequest {
            width: self.size.0,
            height: self.size.1,
            center: None,
            view_height: None,
            eye: None,
            look_at: None,
        };
        let game = self
            .game
            .capture(&mut self.editor.state.engine, &ask)
            .map_err(said)?;
        std::fs::write(self.out.join("jeu").join(&name), game)?;
        Ok(())
    }
}

/// Flèche blanche bordée de noir, au double de sa taille pour se voir sur un téléphone.
fn arrow(pixels: &mut [u8], row: u32, at: Pos2) {
    for y in 0..40_u32 {
        let width = if y < 28 { y } else { (40 - y) * 2 };
        for x in 0..=width {
            let (px, py) = (at.x as u32 + x, at.y as u32 + y);
            if px >= row {
                continue;
            }
            let edge = x < 2 || x + 2 > width || y > 37;
            let shade = if edge { 0 } else { 255 };
            let i = ((py * row + px) * 4) as usize;
            if let Some(pixel) = pixels.get_mut(i..i + 4) {
                pixel.copy_from_slice(&[shade, shade, shade, 255]);
            }
        }
    }
}

/// Objets déplaçables visibles : nom, entité et place à l'écran.
fn objects(editor: &mut HeadlessEditor) -> Vec<(String, se_command::EntityId, Pos2)> {
    let rect = editor.ui.viewport_rect;
    let boxes = editor.viewport.last_models.clone();
    let mut found = Vec::new();
    for (id, model) in &boxes {
        let corners = model.corners();
        let size = (corners[7] - corners[0]).length();
        let middle = (corners[0] + corners[7]) * 0.5;
        let Some(at) = editor.viewport.project(rect, middle) else {
            continue;
        };
        let ray = editor.viewport.ray(rect, at);
        let first = editor.state.pick_solid(&boxes, ray).map(|(id, _)| id);
        if (0.3..14.0).contains(&size) && rect.shrink(60.0).contains(at) && first == Some(*id) {
            let world = &mut editor.state.engine.world;
            let name = se_command::entity_by_id(world, *id)
                .ok()
                .and_then(|e| world.get::<se_ecs::Name>(e).map(|n| n.0.clone()));
            found.push((name.unwrap_or_default(), *id, at));
        }
    }
    found
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().context("dossier attendu")?);
    let env = |name: &str| std::env::var(name).ok();
    let images: u32 = args.next().map_or(Ok(345), |n| n.parse())?;
    for dir in ["editeur", "jeu"] {
        std::fs::create_dir_all(out.join(dir))?;
    }
    let dir = std::env::temp_dir().join(format!("se-tournage-editeur-{}", std::process::id()));
    let mut state = EditorState::new(dir.join("brouillon"), dir.join("mcp.toml"))?;
    state.recent_file = dir.join("projets.json");
    state.projects_dir.clone_from(&dir);
    state
        .create_project("Île aux pins", &dir, "collecte-3d")
        .map_err(said)?;
    let quality = env("FILM_QUALITY").unwrap_or_else(|| "high".to_owned());
    state
        .run_tool(
            "set_render_quality",
            serde_json::json!({ "quality": quality }),
        )
        .map_err(said)?;
    let root: &Path = &state.assets_root.clone();
    let mut editor = HeadlessEditor::new(state, (1280, 1000))?;
    editor.set_render_scale(env("FILM_SCALE").map_or(Ok(1.0), |v| v.parse())?);
    for _ in 0..40 {
        // Laisse le fil des vignettes travailler.
        std::thread::sleep(std::time::Duration::from_millis(20));
        editor.frame().map_err(said)?;
    }
    editor.state.snap.on = false; // un objet qui saute de case en case paraît saccadé
    // Le jeu a sa fenêtre : la scène reste modifiable à la souris.
    editor
        .state
        .set_play_place(editor::play_place::PlayPlace::Window);
    editor.state.play();
    editor.frames(90).map_err(said)?;
    let seen = objects(&mut editor);
    for (name, id, at) in &seen {
        println!("{name} ({}) à {at:?}", id.0);
    }
    let wanted = env("FILM_OBJET").unwrap_or_else(|| "plateforme".to_owned());
    let center = editor.ui.viewport_rect.center();
    let (_, id, at) = seen
        .iter()
        .filter(|(name, ..)| name.contains(&wanted))
        .min_by(|a, b| a.2.distance(center).total_cmp(&b.2.distance(center)))
        .context("aucun objet à l'écran")?
        .clone();
    let scale = env("FILM_SCALE").map_or(Ok(1.0), |v| v.parse::<f32>())?;
    let small = |n: f32| ((n * scale) as u32).max(64);
    let mut film = Film {
        game: Capturer::new(root, TextureFilter::Linear),
        editor,
        out,
        size: (small(1040.0), small(812.0)),
        every: env("FILM_EVERY").map_or(Ok(1), |v| v.parse())?,
        images: 0,
        pointer: center + egui::vec2(-160.0, 190.0),
    };
    film.roll(at, 40)?;
    film.editor
        .button(PointerButton::Primary, true)
        .map_err(said)?;
    film.editor
        .button(PointerButton::Primary, false)
        .map_err(said)?;
    film.roll(at, 20)?;
    let place = |film: &mut Film| {
        let world = &mut film.editor.state.engine.world;
        let entity = se_command::entity_by_id(world, id).ok();
        entity.and_then(|e| world.get::<Transform3d>(e).map(|t| t.translation))
    };
    let before = place(&mut film);
    film.editor
        .button(PointerButton::Primary, true)
        .map_err(said)?;
    let left = images.saturating_sub(60);
    film.roll(at + egui::vec2(190.0, -20.0), left / 3)?;
    film.roll(at + egui::vec2(-10.0, 50.0), left / 3)?;
    film.roll(at + egui::vec2(120.0, 10.0), left - 2 * (left / 3) - 10)?;
    film.editor
        .button(PointerButton::Primary, false)
        .map_err(said)?;
    film.roll(film.pointer, 10)?;
    println!(
        "{before:?} devient {:?} en {} images",
        place(&mut film),
        film.images
    );
    Ok(())
}
