//! Captures de l'éditeur sans fenêtre : accueil, nouveau jeu, projets 2D et 3D, partie en cours,
//! palette, réglages d'affichage.
//!
//! `cargo run -p editor --example captures -- DOSSIER [--size 1440x900] [--density 2]
//! [--light] [--full] [--only collecte-3d]`

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use editor::headless::HeadlessEditor;
use editor::palette::PaletteAction;
use editor::panels::Tab;
use editor::prefs::{Look, Prefs};
use editor::state::EditorState;

struct Shots {
    out: PathBuf,
    dir: PathBuf,
    size: (u32, u32),
    density: f32,
    only: Option<String>,
}

impl Shots {
    fn open(&self) -> Result<HeadlessEditor> {
        let mut state = EditorState::new(self.dir.join("brouillon"), self.dir.join("mcp.toml"))?;
        state.recent_file = self.dir.join("projets.json");
        state.projects_dir.clone_from(&self.dir);
        let mut editor = HeadlessEditor::new(state, self.size)?;
        editor.set_density(self.density);
        editor.set_render_scale(1.0);
        Ok(editor)
    }

    fn wanted(&self, name: &str) -> bool {
        self.only.as_ref().is_none_or(|only| only == name)
    }

    fn save(&self, editor: &mut HeadlessEditor, name: &str) -> Result<()> {
        let path = self.out.join(format!("{name}.png"));
        editor.save_screenshot(&path).map_err(|e| anyhow!(e))
    }

    fn project(&self, template: &str, title: &str) -> Result<()> {
        let error = |e: String| anyhow!(e);
        let mut editor = self.open()?;
        let state = &mut editor.state;
        state
            .create_project(title, &self.dir, template)
            .map_err(error)?;
        editor.frames(6).map_err(error)?;
        let id = {
            let world = &mut editor.state.engine.world;
            let mut query = world.query::<(&se_ecs::Name, &se_command::EntityId)>();
            query
                .iter(world)
                .find(|(name, _)| name.0 == "heros")
                .map(|(_, id)| *id)
        };
        editor.state.selected = id;
        editor
            .ui
            .run(PaletteAction::Focus(Tab::Assets), &mut editor.state);
        for _ in 0..40 {
            // Laisse le fil des vignettes travailler.
            std::thread::sleep(std::time::Duration::from_millis(20));
            editor.frame().map_err(error)?;
        }
        self.save(&mut editor, template)?;
        editor.ui.palette.open_with("");
        editor.frames(20).map_err(error)?;
        self.save(&mut editor, &format!("{template}-palette"))?;
        editor.ui.palette.open = false;
        editor.state.play();
        editor.state.save_scene();
        editor.frames(24).map_err(error)?;
        self.save(&mut editor, &format!("{template}-jouer"))
    }

    fn welcome(&self) -> Result<()> {
        let error = |e: String| anyhow!(e);
        let mut editor = self.open()?;
        editor.ui.welcome.show();
        editor.frames(12).map_err(error)?;
        self.save(&mut editor, "accueil-arrivee")?;
        editor.frames(50).map_err(error)?;
        self.save(&mut editor, "accueil")?;
        let card = editor.widgets().iter().find(|w| w.label == "Nouveau jeu");
        let at = card.context("pas de carte « Nouveau jeu »")?.rect.center();
        editor
            .click_at(at, egui::PointerButton::Primary, 1)
            .map_err(error)?;
        editor.frames(40).map_err(error)?;
        self.save(&mut editor, "nouveau-jeu")?;
        editor.ui.show_display = true;
        editor.frames(20).map_err(error)?;
        self.save(&mut editor, "affichage")
    }
}

fn run(shots: &Shots, prefs: &Prefs) -> Result<()> {
    let recent = shots.dir.join("projets.json");
    prefs.save(&Prefs::file(&recent)).map_err(|e| anyhow!(e))?;
    for (template, title) in [
        ("plateforme-2d", "Le donjon"),
        ("collecte-3d", "Île aux pins"),
    ] {
        if shots.wanted(template) {
            shots.project(template, title)?;
        }
    }
    if shots.wanted("accueil") {
        shots.welcome()?;
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = PathBuf::from(
        args.first()
            .context("premier argument : dossier de sortie")?,
    );
    let flag = |name: &str| args.iter().any(|a| a == name);
    let value = |name: &str| {
        let at = args.iter().position(|a| a == name)?;
        args.get(at + 1)
    };
    let size = value("--size").map_or(Ok((1440, 900)), |v| {
        v.split_once('x')
            .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
            .with_context(|| format!("--size attend LARGEURxHAUTEUR, pas « {v} »"))
    })?;
    let density = value("--density").map_or(Ok(1.0), |v| v.parse())?;
    let shots = Shots {
        dir: std::env::temp_dir().join(format!("se_captures_{}", std::process::id())),
        only: value("--only").cloned(),
        out,
        size,
        density,
    };
    let prefs = Prefs {
        look: if flag("--light") {
            Look::Light
        } else {
            Look::Dark
        },
        simple: !flag("--full"),
        ..Prefs::default()
    };
    std::fs::create_dir_all(&shots.out)?;
    std::fs::create_dir_all(&shots.dir)?;
    let done = run(&shots, &prefs);
    let _ = std::fs::remove_dir_all(Path::new(&shots.dir));
    done?;
    println!("captures dans « {} »", shots.out.display());
    Ok(())
}
