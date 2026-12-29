//! Écran tactile (phases 147 et 132) : suit les doigts, les traduit en touches et boutons de manette
//! ([`se_input::TouchControls`]) et dessine les commandes par-dessus le jeu.
//!
//! Un doigt posé hors d'une commande, ou pendant qu'un menu est ouvert, sert de souris. Les
//! commandes apparaissent au premier contact, sur téléphone comme sur un PC à écran tactile.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Result;
use glam::Vec2;
use se_input::{
    Binding, InputMap, Motion, TOUCH_FILE, TouchControl, TouchControls, TouchLayout, TouchOutput,
    TouchSettings, TouchShape,
};
use se_render::{Camera2d, Sprite};
use se_ui::taffy::{
    self,
    style_helpers::{auto, length},
};
use se_ui::{PanelStyle, TextStyle, TextureLoader, Ui, UiRenderer, hex};
use winit::event::TouchPhase;

/// Un élément plus transparent que cela ne gêne aucun bouton.
const FAINT: f32 = 0.05;

/// Le doigt qui sert de souris.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pointer {
    /// Il se pose (bouton gauche enfoncé), en pixels.
    Down(Vec2),
    /// Il glisse.
    Move(Vec2),
    /// Il se lève.
    Up(Vec2),
}

/// Doigts sur l'écran.
#[derive(Default)]
pub struct TouchInput {
    controls: Option<TouchControls>,
    /// Réglages choisis par le joueur ; absents : ceux du jeu.
    chosen: Option<TouchSettings>,
    /// L'écran a déjà été touché.
    used: bool,
    /// Téléphone : les commandes se voient avant le premier contact.
    pub(crate) phone: bool,
    /// Voir [`TouchInput::is_filtered`].
    filtered: bool,
    pointer: Option<u64>,
    aspect: f32,
    /// Dernière lecture de l'affichage du jeu ([`TouchInput::avoid`]).
    avoided: Option<Instant>,
}

impl TouchInput {
    /// Disposition du jeu : `touch.toml`, sinon celle déduite des liaisons de manette,
    /// où `name` donne le texte de chaque action.
    ///
    /// # Errors
    /// `touch.toml` invalide (la disposition déduite est alors utilisée).
    pub fn load(
        &mut self,
        assets: &Path,
        map: Option<&InputMap>,
        name: &dyn Fn(&str) -> String,
    ) -> Result<(), String> {
        let deduced = || TouchLayout::from_map_named(map?, name);
        let path = assets.join(TOUCH_FILE);
        let (layout, result) = match path.is_file().then(|| TouchLayout::load(&path)) {
            Some(Ok(layout)) => (Some(layout), Ok(())),
            Some(Err(e)) => (deduced(), Err(e.to_string())),
            None => (deduced(), Ok(())),
        };
        self.controls = layout.map(TouchControls::new);
        self.apply_choice();
        result
    }

    /// Prend cette disposition, avec les réglages choisis par le joueur.
    pub fn use_layout(&mut self, layout: TouchLayout) {
        self.controls = Some(TouchControls::new(layout));
        self.filtered = false;
        self.apply_choice();
    }

    /// Les commandes utiles ont été choisies depuis la dernière disposition.
    #[must_use]
    pub fn is_filtered(&self) -> bool {
        self.filtered
    }

    /// Ne montre que les commandes que `keep` garde.
    pub fn show_where(&mut self, keep: impl Fn(&TouchControl) -> bool) {
        if let Some(controls) = &mut self.controls {
            controls.show_where(keep);
            self.filtered = true;
        }
    }

    /// Écarte les boutons de ce que l'affichage du jeu montre : `sprites`, vus par `camera`
    /// dans une fenêtre de `size` pixels.
    pub fn avoid(&mut self, sprites: &[Sprite], camera: &Camera2d, size: (u32, u32)) {
        let Some(controls) = &mut self.controls else {
            return;
        };
        let now = Instant::now();
        let dt = self
            .avoided
            .replace(now)
            .map_or(0.0, |last| now.duration_since(last).as_secs_f32());
        let aspect = size.0.max(1) as f32 / size.1.max(1) as f32;
        let view = Vec2::new(camera.view_height * aspect, camera.view_height);
        let shown: Vec<[f32; 4]> = sprites
            .iter()
            .filter(|s| s.color[3] > FAINT)
            .map(|s| {
                let half = s.size.abs() * 0.5;
                let at = s.position - camera.position;
                [
                    (at.x - half.x) / view.x + 0.5,
                    0.5 - (at.y + half.y) / view.y,
                    (at.x + half.x) / view.x + 0.5,
                    0.5 - (at.y - half.y) / view.y,
                ]
            })
            .collect();
        controls.avoid(&shown, aspect, dt);
    }

    fn apply_choice(&mut self) {
        if let Some(controls) = &mut self.controls {
            let settings = self
                .chosen
                .clone()
                .unwrap_or_else(|| controls.game_settings().clone());
            controls.set_settings(settings);
        }
    }

    /// Réglages choisis par le joueur (`None` : ceux du jeu).
    pub fn choose(&mut self, settings: Option<TouchSettings>) {
        self.chosen = settings;
        self.apply_choice();
    }

    /// Commandes en cours, si le jeu en a.
    #[must_use]
    pub fn controls(&self) -> Option<&TouchControls> {
        self.controls.as_ref()
    }

    /// Le joueur commence ou finit de déplacer ses boutons. Renvoie `true` quand des places
    /// ont changé et sont à garder.
    pub fn edit(&mut self, editing: bool) -> bool {
        let Some(controls) = &mut self.controls else {
            return false;
        };
        controls.set_editing(editing);
        let now = controls.settings();
        let before = self.chosen.as_ref().unwrap_or(controls.game_settings());
        let changed = !editing && now != before;
        if changed {
            self.chosen = Some(now.clone());
        }
        changed
    }

    /// Le joueur déplace ses boutons : ils se dessinent même par-dessus un menu.
    #[must_use]
    pub fn is_editing(&self) -> bool {
        self.controls
            .as_ref()
            .is_some_and(TouchControls::is_editing)
    }

    /// Ne montre que les commandes utiles en ce moment (voir [`TouchControls::show_only`]).
    pub fn show_only(&mut self, useful: impl Fn(&Binding) -> bool) {
        if let Some(controls) = &mut self.controls {
            controls.show_only(useful);
        }
    }

    /// Doigts posés sur l'écran.
    #[must_use]
    pub fn touches(&self) -> Vec<(u64, [f32; 2])> {
        self.controls
            .as_ref()
            .map(TouchControls::touches)
            .unwrap_or_default()
    }

    /// Événement d'un doigt en `at` (pixels), dans une fenêtre de `size` pixels. Renvoie
    /// l'événement de souris équivalent si le doigt ne tient pas une commande.
    pub fn handle(
        &mut self,
        id: u64,
        phase: TouchPhase,
        at: Vec2,
        size: (u32, u32),
        menu_open: bool,
    ) -> Option<Pointer> {
        let size = Vec2::new(size.0.max(1) as f32, size.1.max(1) as f32);
        self.used = true;
        let menu_open = menu_open && !self.is_editing();
        self.aspect = size.x / size.y;
        let part = (at / size).to_array();
        let controls = self.controls.as_mut();
        match phase {
            TouchPhase::Started => {
                if !menu_open && controls.is_some_and(|c| c.start(id, part, self.aspect)) {
                    return None;
                }
                // Un seul doigt à la fois sert de souris.
                self.pointer.is_none().then(|| {
                    self.pointer = Some(id);
                    Pointer::Down(at)
                })
            }
            TouchPhase::Moved => {
                if controls.is_some_and(|c| c.moved(id, part, self.aspect)) {
                    return None;
                }
                (self.pointer == Some(id)).then_some(Pointer::Move(at))
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                let held = controls.is_some_and(|c| match phase {
                    TouchPhase::Cancelled => c.cancel(id),
                    _ => c.end(id, self.aspect),
                });
                if held || self.pointer != Some(id) {
                    return None;
                }
                self.pointer = None;
                Some(Pointer::Up(at))
            }
        }
    }

    /// Relâche tout (jeu en arrière-plan).
    pub fn release_all(&mut self) {
        self.pointer = None;
        if let Some(controls) = &mut self.controls {
            controls.release_all();
        }
    }

    /// Entrées changées depuis le dernier appel, il y a `dt` secondes. `motion` : ce qu'a
    /// mesuré le gyroscope pendant ce temps.
    pub fn outputs(&mut self, dt: f32, motion: Option<Motion>) -> Vec<TouchOutput> {
        let aspect = self.aspect;
        let Some(controls) = &mut self.controls else {
            return Vec::new();
        };
        let turned = motion.and_then(|m| controls.gyro_aim(&m, dt));
        let mut out = if self.used {
            controls.outputs(aspect, dt)
        } else {
            Vec::new()
        };
        out.extend(turned);
        out
    }

    /// Opacité choisie par le joueur.
    #[must_use]
    pub fn opacity(&self) -> f32 {
        self.controls.as_ref().map_or(1.0, |c| c.settings().opacity)
    }

    /// Commandes à dessiner dans une fenêtre de `size` pixels.
    #[must_use]
    pub fn shapes(&self, size: (u32, u32)) -> Vec<TouchShape> {
        let aspect = size.0.max(1) as f32 / size.1.max(1) as f32;
        self.controls
            .as_ref()
            .filter(|_| self.used || self.phone || cfg!(target_os = "android"))
            .map(|c| c.shapes(aspect))
            .unwrap_or_default()
    }
}

/// Dessine les commandes tactiles.
pub struct TouchOverlay {
    asset_root: PathBuf,
    ui: Option<Ui>,
    renderer: UiRenderer,
    shown: (Vec<TouchShape>, [f32; 2]),
}

impl TouchOverlay {
    /// Dessin avec la police du projet ou celle du moteur.
    #[must_use]
    pub fn new(asset_root: PathBuf) -> Self {
        Self {
            renderer: UiRenderer::new(&asset_root),
            asset_root,
            ui: None,
            shown: (Vec::new(), [0.0; 2]),
        }
    }

    /// Le GPU a été perdu : les textures seront recréées au prochain dessin.
    pub fn gpu_lost(&mut self) {
        self.renderer.forget_textures();
    }

    /// Sprites des commandes (vide s'il n'y en a pas).
    ///
    /// # Errors
    /// Police illisible, mise en page ou texture impossible.
    pub fn sprites(
        &mut self,
        (shapes, opacity): (Vec<TouchShape>, f32),
        loader: &mut dyn TextureLoader,
        camera: &Camera2d,
        screen: (u32, u32),
    ) -> Result<Vec<Sprite>> {
        if shapes.is_empty() || opacity <= 0.0 {
            return Ok(Vec::new());
        }
        let height = se_ui::DEFAULT_VIRTUAL_HEIGHT;
        let width = height * screen.0.max(1) as f32 / screen.1.max(1) as f32;
        let ui = match &mut self.ui {
            Some(ui) => ui,
            None => self
                .ui
                .insert(Ui::new(crate::hud::project_font(&self.asset_root)?)),
        };
        if self.shown.0 != shapes || self.shown.1 != [width, opacity] {
            ui.clear();
            for shape in &shapes {
                draw_shape(ui, shape, [width, height], opacity);
            }
            self.shown = (shapes, [width, opacity]);
        }
        ui.layout(width, height)?;
        Ok(self.renderer.sprites(loader, ui, camera, screen)?)
    }
}

/// Coupe un nom long entre ses mots, en trois lignes au plus.
fn lines_of(label: &str) -> Vec<String> {
    const WIDE: usize = 9;
    let mut lines: Vec<String> = Vec::new();
    for word in label.split_whitespace() {
        let full = lines.len() == 3;
        match lines.last_mut() {
            Some(line) if full || line.chars().count() + word.chars().count() < WIDE => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}

fn draw_shape(ui: &mut Ui, shape: &TouchShape, [width, height]: [f32; 2], opacity: f32) {
    let root = ui.root();
    let mut disc = |center: [f32; 2], diameter: f32, alpha: f32| {
        let size = diameter * height;
        let mut style = PanelStyle::column(0.0)
            .with_background(hex(0xff_ff_ff, (alpha * opacity).min(1.0)), 0.0);
        style.radius = size * 0.5;
        // Sous le fond clair, un voile sombre : la commande se voit aussi sur un ciel.
        style.border = Some((3.0, hex(0x00_00_00, (0.3 * opacity).min(1.0))));
        style.layout.align_items = taffy::AlignItems::CENTER;
        style.layout.justify_content = taffy::JustifyContent::CENTER;
        style.layout.position = taffy::Position::Absolute;
        style.layout.inset = taffy::Rect {
            left: length(center[0] * width - size * 0.5),
            top: length(center[1] * height - size * 0.5),
            right: auto(),
            bottom: auto(),
        };
        style.layout.size = taffy::Size {
            width: length(size),
            height: length(size),
        };
        ui.panel(root, style)
    };
    match shape {
        TouchShape::Stick {
            center,
            thumb,
            radius,
        } => {
            disc(*center, radius * 2.0, 0.08);
            disc(*thumb, *radius, 0.35);
        }
        TouchShape::Button {
            at,
            size,
            label,
            held,
        } => {
            let panel = disc(*at, *size, if *held { 0.4 } else { 0.14 });
            if !label.is_empty() {
                // Un nom long passe à la ligne, puis rétrécit pour rester dans le rond.
                let lines = lines_of(label);
                let letters = lines.iter().map(|l| l.chars().count()).max();
                let letters = letters.unwrap_or_default().max(4) as f32;
                let tall = if lines.len() > 2 { 0.17 } else { 0.24 };
                let text = (size * height * 1.3 / letters).min(size * height * tall);
                for line in lines {
                    ui.text(
                        panel,
                        line,
                        TextStyle::new(text).color(hex(0xff_ff_ff, (0.9 * opacity).min(1.0))),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const SIZE: (u32, u32) = (2000, 1000);

    fn input(name: &str) -> TouchInput {
        let dir = std::env::temp_dir().join(format!("se_touch_{name}_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(TOUCH_FILE),
            "version = 1\n[[control]]\nkind = \"button\"\nat = [0.9, 0.8]\nlabel = \"Tir\"\nbinding = \"Key:Space\"\n",
        )
        .unwrap();
        let mut touch = TouchInput::default();
        touch.load(&dir, None, &str::to_owned).unwrap();
        touch
    }

    #[test]
    fn a_finger_holds_a_control_or_acts_as_the_mouse() {
        let mut touch = input("doigt");
        assert!(touch.shapes(SIZE).is_empty(), "rien avant le premier doigt");
        let on_button = Vec2::new(1800.0, 800.0);
        let elsewhere = Vec2::new(300.0, 300.0);
        assert_eq!(
            touch.handle(1, TouchPhase::Started, on_button, SIZE, false),
            None
        );
        assert_eq!(
            touch.outputs(0.02, None)[0].key(),
            Some(("space".to_owned(), true))
        );
        assert_eq!(touch.shapes(SIZE).len(), 1);
        assert_eq!(
            touch.handle(2, TouchPhase::Started, elsewhere, SIZE, false),
            Some(Pointer::Down(elsewhere))
        );
        assert_eq!(
            touch.handle(3, TouchPhase::Started, elsewhere, SIZE, false),
            None,
            "un seul doigt sert de souris"
        );
        assert_eq!(
            touch.handle(2, TouchPhase::Ended, elsewhere, SIZE, false),
            Some(Pointer::Up(elsewhere))
        );
        assert_eq!(
            touch.handle(1, TouchPhase::Ended, on_button, SIZE, false),
            None
        );
        assert_eq!(
            touch.outputs(0.02, None)[0].key(),
            Some(("space".to_owned(), false))
        );
    }

    /// Les commandes sont rondes et translucides, sur fond sombre comme sur fond clair.
    #[test]
    fn controls_are_round_and_see_through() {
        let size = (640, 360);
        let shapes = vec![
            TouchShape::Stick {
                center: [0.2, 0.6],
                thumb: [0.2, 0.5],
                radius: 0.13,
            },
            TouchShape::Button {
                at: [0.85, 0.7],
                size: 0.3,
                label: "Sauter".to_owned(),
                held: false,
            },
        ];
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        for ground in [0.02_f64, 0.6] {
            let Ok(mut renderer) = se_render::OffscreenRenderer::new(size.0, size.1) else {
                eprintln!("aucun GPU : essai sauté");
                return;
            };
            renderer.sprites_mut().clear_color = [ground, ground, ground, 1.0];
            let camera = Camera2d::new(Vec2::ZERO, se_ui::DEFAULT_VIRTUAL_HEIGHT);
            let sprites = TouchOverlay::new(assets.clone())
                .sprites((shapes.clone(), 1.0), &mut renderer, &camera, size)
                .unwrap();
            let image = renderer.render(&camera, &sprites).unwrap();
            if let Ok(dir) = std::env::var("SE_CAPTURES") {
                let file = format!("commandes-tactiles-{ground}.png");
                std::fs::write(Path::new(&dir).join(file), image.to_png().unwrap()).unwrap();
            }
            let at = |x: u32, y: u32| i32::from(image.pixel(x, y).unwrap()[0]);
            let empty = at(320, 20);
            // Coin du carré qui entoure le bouton (rayon 54 autour de 544, 252).
            assert_eq!(at(544 - 50, 252 - 50), empty, "bouton carré");
            let inside = at(544, 252 - 40);
            assert!((inside - empty).abs() > 8, "bouton invisible : {inside}");
            assert!((40..230).contains(&inside), "bouton opaque : {inside}");
        }
    }

    #[test]
    fn an_open_menu_gets_every_finger() {
        let mut touch = input("menu");
        let on_button = Vec2::new(1800.0, 800.0);
        assert_eq!(
            touch.handle(1, TouchPhase::Started, on_button, SIZE, true),
            Some(Pointer::Down(on_button))
        );
    }
}
