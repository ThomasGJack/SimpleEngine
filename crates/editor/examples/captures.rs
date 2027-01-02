//! Captures de l'éditeur sans fenêtre : accueil, nouveau jeu, projets 2D et 3D, partie en cours,
//! palette, réglages d'affichage.
//!
//! `cargo run -p editor --example captures -- DOSSIER [--size 1440x900] [--density 2]
//! [--light] [--full] [--only collecte-3d]`
//!
//! `--film FICHIER` écrit à la place une visite animée, en images RGBA brutes à 30 par seconde
//! (à donner à ffmpeg : `-f rawvideo -pix_fmt rgba -s 1440x900 -r 30`). `--promenade FICHIER`
//! filme de même les déplacements dans la vue 3D, et affiche à quelle seconde commence chacun.
//! `--tri FICHIER` filme « Ce que le moteur dessine » dans une ville générée, et enregistre une image
//! par étape dans DOSSIER ; `--tri images` : les images seules.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use editor::headless::{HeadlessEditor, Widget};
use editor::palette::PaletteAction;
use editor::panels::Tab;
use editor::prefs::{Look, Prefs};
use editor::state::EditorState;
use egui::Pos2;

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
        // L'accès des IA ouvert, comme au premier lancement.
        state.start_mcp();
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
        editor.ui.open_learn();
        editor.frames(20).map_err(error)?;
        self.save(&mut editor, &format!("{template}-apprendre"))?;
        editor.ui.open_ai_assistant();
        editor.frames(20).map_err(error)?;
        self.save(&mut editor, &format!("{template}-brancher-une-ia"))?;
        let close = editor.widgets().iter().find(|w| w.label == "Close window");
        let at = close.context("fenêtre sans croix")?.rect.center();
        editor
            .click_at(at, egui::PointerButton::Primary, 1)
            .map_err(error)?;
        let close = editor.widgets().iter().find(|w| w.label == "Fermer l'aide");
        let at = close.context("aide sans croix")?.rect.center();
        editor
            .click_at(at, egui::PointerButton::Primary, 1)
            .map_err(error)?;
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

/// Visite animée : la souris glisse d'un élément à l'autre, chaque image est écrite.
struct Film {
    editor: HeadlessEditor,
    out: std::io::BufWriter<std::fs::File>,
    pointer: Pos2,
}

impl Film {
    /// Une image du film pour deux images de l'éditeur.
    fn roll(&mut self, count: u32) -> Result<()> {
        for _ in 0..count {
            self.editor.frames(2).map_err(|e| anyhow!(e))?;
            let image = self.editor.screenshot().map_err(|e| anyhow!(e))?;
            let mut pixels = image.rgba().to_vec();
            draw_pointer(&mut pixels, image.width(), self.pointer);
            self.out.write_all(&pixels)?;
        }
        Ok(())
    }

    fn glide(&mut self, label: &str, count: u32) -> Result<()> {
        let widgets = self.editor.widgets();
        let same = |w: &&Widget| w.label == label && w.role != egui::accesskit::Role::Label;
        let found = widgets.iter().find(same);
        let to = found
            .with_context(|| format!("« {label} » absent"))?
            .rect
            .center();
        let from = self.pointer;
        for i in 1..=count {
            let t = i as f32 / count as f32;
            self.pointer = from.lerp(to, t * t * (3.0 - 2.0 * t));
            self.editor.move_to(self.pointer).map_err(|e| anyhow!(e))?;
            self.roll(1)?;
        }
        Ok(())
    }

    fn press(&mut self, label: &str, wait: u32) -> Result<()> {
        self.glide(label, 11)?;
        self.editor
            .click_at(self.pointer, egui::PointerButton::Primary, 1)
            .map_err(|e| anyhow!(e))?;
        self.roll(wait)
    }
}

/// Déplacements dans la vue 3D, l'un après l'autre.
fn stroll(shots: &Shots, path: &str) -> Result<()> {
    let error = |e: String| anyhow!(e);
    let mut editor = shots.open()?;
    let state = &mut editor.state;
    state
        .create_project("Île aux pins", &shots.dir, "collecte-3d")
        .map_err(error)?;
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        editor.frame().map_err(error)?;
    }
    editor.state.selected = None;
    let rect = editor.ui.viewport_rect;
    let center = rect.center();
    println!("vue : {rect:?}");
    let mut film = Film {
        editor,
        out: std::io::BufWriter::new(std::fs::File::create(path)?),
        pointer: center,
    };
    let mut images = 0;
    let mut part = |film: &mut Film, name: &str, count: u32, to: Pos2, hold: Hold| {
        println!("{:.2} s : {name}", images as f32 / 30.0);
        images += count;
        film.hold(hold, to, count)
    };
    let right = egui::PointerButton::Secondary;
    let left = egui::PointerButton::Primary;
    let still = (None, None);
    part(&mut film, "départ", 12, center, still)?;
    let at = center + egui::vec2(60.0, -55.0);
    part(
        &mut film,
        "clic droit : regarder",
        36,
        at,
        (Some(right), None),
    )?;
    let walk = (Some(right), Some(egui::Key::W));
    let at = at + egui::vec2(-90.0, 0.0);
    part(&mut film, "clic droit + Z : avancer", 34, at, walk)?;
    let back = (Some(right), Some(egui::Key::S));
    part(&mut film, "clic droit + S : reculer", 42, at, back)?;
    let chest = film.crate_on_screen()?;
    part(&mut film, "vers la caisse", 16, chest, still)?;
    film.editor
        .click_at(chest, left, 2)
        .map_err(|e| anyhow!(e))?;
    part(&mut film, "double-clic : aller à l'objet", 36, chest, still)?;
    // Le vide, au-dessus de l'objet.
    let empty = center - egui::vec2(0.0, 0.4 * rect.height());
    part(&mut film, "vers le vide", 10, empty, still)?;
    let at = empty + egui::vec2(170.0, 0.0);
    part(
        &mut film,
        "glisser dans le vide : tourner",
        50,
        at,
        (Some(left), None),
    )?;
    for name in ["Vue du dessus", "Tout voir"] {
        let widget = film.editor.widgets().iter().find(|w| w.label == name);
        let at = widget.context("bouton absent")?.rect.center();
        part(&mut film, "vers le bouton", 14, at, still)?;
        film.editor.click_at(at, left, 1).map_err(|e| anyhow!(e))?;
        part(&mut film, name, 28, at, still)?;
    }
    film.out.flush()?;
    Ok(())
}

/// Le joueur de la ville filmée, à hauteur d'yeux : il regarde à `turn` radians du nord.
fn player(editor: &mut HeadlessEditor, id: u64, (x, z): (f32, f32), turn: f32) -> Result<()> {
    let target = [x + turn.sin() * 10.0, 1.9, z - turn.cos() * 10.0];
    let place = serde_json::json!({
        "id": id, "component": "Camera3d",
        "value": { "fov": 65, "far": 600, "target": target }
    });
    let done = editor.state.run_tool("set_component", place);
    done.map(|_| ()).map_err(|e| anyhow!(e))
}

/// « Ce que le moteur dessine » : une ville vue du joueur, puis d'au-dessus.
fn sorting(shots: &Shots, path: &str) -> Result<()> {
    let error = |e: String| anyhow!(e);
    let mut editor = shots.open()?;
    let state = &mut editor.state;
    state
        .create_project("Petite ville", &shots.dir, "collecte-3d")
        .map_err(error)?;
    state.new_scene();
    // Le milieu d'une rue, entre deux rangées d'immeubles.
    let spot = (-25.0_f32, 60.0_f32);
    let tools = [
        (
            "set_render_quality",
            serde_json::json!({ "quality": "low" }),
        ),
        (
            "city_generate",
            serde_json::json!({ "params": { "seed": 7, "size": [220, 220], "floors": [2, 5] } }),
        ),
        (
            "create_entity",
            serde_json::json!({
                "name": "Joueur",
                "components": {
                    "Transform3d": { "translation": [spot.0, 1.7, spot.1] },
                    "Camera3d": {}
                }
            }),
        ),
    ];
    for (tool, args) in tools {
        state.run_tool(tool, args).map_err(error)?;
    }
    let world = &mut state.engine.world;
    let mut named = world.query::<(&se_command::EntityId, &se_ecs::Name)>();
    let found = named.iter(world).find(|(_, n)| n.0 == "Joueur");
    let id = found.context("pas de joueur")?.0.0;
    player(&mut editor, id, spot, 0.0)?;
    editor.viewport.orbit = None;
    editor.frames(20).map_err(error)?;
    editor.state.selected = None;
    println!("vue : {:?}", editor.ui.viewport_rect);
    let center = editor.ui.viewport_rect.center();
    let file = if path == "images" { "/dev/null" } else { path };
    let mut film = Film {
        editor,
        out: std::io::BufWriter::new(std::fs::File::create(file)?),
        pointer: center,
    };
    let long = |count: u32| if path == "images" { 1 } else { count };
    let orbit = |film: &mut Film, by: f32, count: u32| -> Result<()> {
        for _ in 0..long(count) {
            if let Some(orbit) = &mut film.editor.viewport.orbit {
                orbit.yaw += by / long(count) as f32;
            }
            film.roll(1)?;
        }
        Ok(())
    };
    film.roll(long(40))?;
    shots.save(&mut film.editor, "tri-1-joueur")?;
    film.press("Montrer ce que le moteur dessine", 20)?;
    orbit(&mut film, 1.2, 110)?;
    shots.save(&mut film.editor, "tri-2-couleurs")?;
    film.press("Retirés", 20)?;
    orbit(&mut film, -1.2, 110)?;
    shots.save(&mut film.editor, "tri-3-retires")?;
    film.press("Suivre la caméra du jeu", 20)?;
    for i in 0..long(150) {
        let turn = (i + 1) as f32 / long(150) as f32 * std::f32::consts::TAU;
        player(&mut film.editor, id, spot, turn)?;
        film.roll(1)?;
        if i == long(150) / 3 {
            shots.save(&mut film.editor, "tri-4-suivi")?;
        }
    }
    film.out.flush()?;
    Ok(())
}

/// Bouton de la souris et touche maintenus.
type Hold = (Option<egui::PointerButton>, Option<egui::Key>);

impl Film {
    /// Mène la souris à `to` en `count` images, bouton et touche maintenus.
    fn hold(&mut self, (button, key): Hold, to: Pos2, count: u32) -> Result<()> {
        let error = |e: String| anyhow!(e);
        self.editor.move_to(self.pointer).map_err(error)?;
        if let Some(button) = button {
            self.editor.button(button, true).map_err(error)?;
        }
        if let Some(key) = key {
            self.editor.press(key, true).map_err(error)?;
        }
        let from = self.pointer;
        for i in 1..=count {
            let t = i as f32 / count as f32;
            self.pointer = from.lerp(to, t * t * (3.0 - 2.0 * t));
            self.editor.move_to(self.pointer).map_err(error)?;
            self.roll(1)?;
        }
        if let Some(key) = key {
            self.editor.press(key, false).map_err(error)?;
        }
        if let Some(button) = button {
            self.editor.button(button, false).map_err(error)?;
        }
        Ok(())
    }

    /// Objet proche du milieu de la vue que rien ne cache.
    fn crate_on_screen(&mut self) -> Result<Pos2> {
        let rect = self.editor.ui.viewport_rect;
        let boxes = self.editor.viewport.last_models.clone();
        let mut found: Vec<Pos2> = Vec::new();
        for (id, model) in &boxes {
            let corners = model.corners();
            let size = (corners[7] - corners[0]).length();
            let middle = (corners[0] + corners[7]) * 0.5;
            let Some(at) = self.editor.viewport.project(rect, middle) else {
                continue;
            };
            let ray = self.editor.viewport.ray(rect, at);
            let first = self.editor.state.pick_solid(&boxes, ray).map(|(id, _)| id);
            if (0.5..4.0).contains(&size) && rect.shrink(40.0).contains(at) && first == Some(*id) {
                found.push(at);
            }
        }
        let far = |p: &Pos2| p.distance(rect.center());
        let nearest = found.into_iter().min_by(|a, b| far(a).total_cmp(&far(b)));
        nearest.context("aucun objet à l'écran")
    }
}

/// Flèche blanche bordée de noir.
fn draw_pointer(pixels: &mut [u8], row: u32, at: Pos2) {
    for y in 0..20_u32 {
        let width = if y < 14 { y } else { (20 - y) * 2 };
        for x in 0..=width {
            let (px, py) = (at.x as u32 + x, at.y as u32 + y);
            if px >= row {
                continue;
            }
            let edge = x == 0 || x == width || y == 19;
            let shade = if edge { 0 } else { 255 };
            let i = ((py * row + px) * 4) as usize;
            if let Some(pixel) = pixels.get_mut(i..i + 4) {
                pixel.copy_from_slice(&[shade, shade, shade, 255]);
            }
        }
    }
}

fn film(shots: &Shots, path: &str) -> Result<()> {
    let error = |e: String| anyhow!(e);
    let mut editor = shots.open()?;
    let state = &mut editor.state;
    state
        .create_project("Le donjon", &shots.dir, "plateforme-2d")
        .map_err(error)?;
    for _ in 0..40 {
        // Laisse le fil des vignettes travailler.
        std::thread::sleep(std::time::Duration::from_millis(20));
        editor.frame().map_err(error)?;
    }
    editor.ui.welcome.show();
    let mut film = Film {
        editor,
        out: std::io::BufWriter::new(std::fs::File::create(path)?),
        pointer: Pos2::new(700.0, 640.0),
    };
    film.roll(16)?;
    film.glide("Nouveau jeu", 13)?;
    film.glide("Faire mon premier jeu", 11)?;
    film.glide("Brancher une IA", 11)?;
    film.press("Créer un jeu", 16)?;
    film.editor.ui.welcome.open = false;
    film.roll(12)?;
    film.press("Images", 9)?;
    film.press("Tout", 7)?;
    film.press("Chercher une commande", 14)?;
    film.editor.ui.palette.open = false;
    film.press("Jouer", 26)?;
    film.press("Arrêter", 10)?;
    film.press("Passer au thème clair", 20)?;
    film.press("Complet", 16)?;
    film.out.flush()?;
    Ok(())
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
    let done = match (value("--film"), value("--promenade"), value("--tri")) {
        (Some(path), ..) => film(&shots, path),
        (_, Some(path), _) => stroll(&shots, path),
        (.., Some(path)) => sorting(&shots, path),
        _ => run(&shots, &prefs),
    };
    let _ = std::fs::remove_dir_all(Path::new(&shots.dir));
    done?;
    println!("captures dans « {} »", shots.out.display());
    Ok(())
}
