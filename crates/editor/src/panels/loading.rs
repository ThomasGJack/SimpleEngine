//! Panneau « Chargement » (phase 180) : l'écran de chargement du jeu (`loading.toml`) et son
//! aperçu, qui rejoue une attente lente, un fichier absent, un serveur injoignable ou un
//! téléchargement coupé. Les réglages passent par les outils `loading_screen_*` de l'IA.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use client::loading_preview::{LoadingStudio, Reading};
use egui::{RichText, Ui};
use se_loading::{
    CONFIG_FILE, CustomStep, LoadingConfig, LoadingLook, LoadingPreview, OnMissing, Style, Wait,
};
use se_ui::{Theme, TransitionKind};
use serde_json::{Value, json};

use crate::fx;
use crate::theme::color;

use super::Viewer;

/// Taille de l'aperçu (pixels).
const PICTURE: (u32, u32) = (960, 540);
/// Calme avant d'écrire un réglage : un curseur glissé n'écrit qu'une fois.
const SETTLE: Duration = Duration::from_millis(500);
/// Temps entre deux images de l'aperçu animé.
const FRAME: Duration = Duration::from_millis(50);
/// Durée d'une attente rejouée (s).
const SLOW: f64 = 12.0;

/// Ce que l'aperçu montre, et le moment où l'échec tombe.
const MOMENTS: [(&str, Option<&str>, f64); 5] = [
    ("Attente lente", None, 1.0),
    ("Fichier absent", Some("missing"), 0.55),
    ("Serveur injoignable", Some("unreachable"), 0.2),
    ("Téléchargement coupé", Some("cut"), 0.35),
    ("Étape bloquée", Some("stuck"), 0.8),
];
const STYLES: [(Style, &str); 4] = [
    (Style::Bar, "Barre"),
    (Style::Ring, "Anneau"),
    (Style::Steps, "Étapes cochées"),
    (Style::Image, "Image et astuces"),
];
const TRANSITIONS: [(TransitionKind, &str); 7] = [
    (TransitionKind::Fade, "Fondu"),
    (TransitionKind::None, "Aucune"),
    (TransitionKind::SlideUp, "Glisse vers le haut"),
    (TransitionKind::SlideDown, "Glisse vers le bas"),
    (TransitionKind::SlideLeft, "Glisse à gauche"),
    (TransitionKind::SlideRight, "Glisse à droite"),
    (TransitionKind::Zoom, "Zoom"),
];

/// État du panneau.
#[derive(Default)]
pub struct LoadingPanel {
    /// Projet lu, date de son fichier de réglages, dernier regard.
    project: PathBuf,
    written: Option<SystemTime>,
    looked: Option<Instant>,
    /// Réglages montrés, et ceux du fichier.
    draft: LoadingConfig,
    saved: LoadingConfig,
    /// Dernier changement pas encore écrit.
    changed: Option<Instant>,
    name: String,
    images: Vec<String>,
    sounds: Vec<String>,
    message: String,
    studio: Option<LoadingStudio>,
    picture: Option<egui::TextureHandle>,
    /// Ce que montre `picture` ; `None` : à refaire.
    shown: Option<(LoadingConfig, f64, usize)>,
    share: f64,
    moment: usize,
    /// Attente rejouée depuis cet instant.
    playing: Option<Instant>,
    drawn: Option<Instant>,
}

fn list(root: &Path, dir: &Path, ext: &str, depth: u32, out: &mut Vec<String>) {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    for path in entries.map(|e| e.path()) {
        if path.is_dir() {
            if depth > 0 {
                list(root, &path, ext, depth - 1, out);
            }
        } else if path.extension().is_some_and(|e| e == ext)
            && let Ok(rel) = path.strip_prefix(root)
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

impl LoadingPanel {
    /// Suit le fichier du projet (IA, annulation, autre éditeur), sauf pendant un réglage.
    fn follow(&mut self, assets: &Path) {
        if self.project != assets {
            *self = Self {
                project: assets.to_path_buf(),
                share: 0.5,
                ..Self::default()
            };
        }
        let recent = |t: Instant| t.elapsed() < Duration::from_millis(500);
        if self.changed.is_some() || self.looked.is_some_and(recent) {
            return;
        }
        let first = self.looked.is_none();
        self.looked = Some(Instant::now());
        let written = std::fs::metadata(assets.join(CONFIG_FILE))
            .and_then(|m| m.modified())
            .ok();
        if !first && written == self.written {
            return;
        }
        self.written = written;
        match LoadingConfig::load(assets) {
            Ok(config) => {
                self.saved = config;
                self.draft = self.saved.clone();
                self.message.clear();
            }
            Err(e) => self.message = e.to_string(),
        }
        if first {
            self.scan_files(assets);
        }
    }

    fn scan_files(&mut self, assets: &Path) {
        for (files, ext) in [(&mut self.images, "png"), (&mut self.sounds, "ogg")] {
            files.clear();
            list(assets, assets, ext, 6, files);
            files.sort_unstable();
        }
    }

    /// Avancement montré, et échec en cours.
    fn now(&mut self) -> (f64, Option<&'static str>) {
        let (_, failure, stop) = MOMENTS[self.moment];
        let Some(since) = self.playing else {
            return (self.share, failure);
        };
        // Avance irrégulière, comme un vrai chargement : vite, puis un gros fichier.
        let t = since.elapsed().as_secs_f64() / SLOW;
        let share = (t + 0.05 * (t * std::f64::consts::TAU * 2.0).sin()).clamp(0.0, 1.0);
        if share >= stop {
            self.share = stop;
            // L'échec, ou l'écran complet, reste à l'image.
            self.playing = None;
            return (stop, failure);
        }
        self.share = share;
        (share, None)
    }
}

/// Largeur d'un champ, qui tient dans une colonne étroite.
fn room_for(ui: &Ui) -> f32 {
    (ui.clip_rect().right() - ui.cursor().left() - 16.0).clamp(80.0, 200.0)
}

/// Couleur d'un réglage.
fn pick(ui: &mut Ui, name: &str, value: &mut String) {
    ui.label(name);
    let now = se_ui::parse_color(value, &Theme::forge_doux()).unwrap_or([1.0; 4]);
    let mut rgb = egui::Color32::from(egui::Rgba::from_rgb(now[0], now[1], now[2]));
    ui.horizontal(|ui| {
        if ui
            .color_edit_button_srgba(&mut rgb)
            .on_hover_text(name)
            .changed()
        {
            *value = format!("#{:02x}{:02x}{:02x}", rgb.r(), rgb.g(), rgb.b());
        }
        ui.add(egui::TextEdit::singleline(value).desired_width(90.0));
    });
    ui.end_row();
}

/// Fichier du projet, ou aucun.
fn file(ui: &mut Ui, name: &str, files: &[String], value: &mut Option<String>) {
    ui.label(name);
    let shown = value.clone().unwrap_or_else(|| "Aucun".to_owned());
    egui::ComboBox::from_id_salt(("chargement", name))
        .selected_text(shown)
        .width(room_for(ui))
        .show_ui(ui, |ui| {
            ui.selectable_value(value, None, "Aucun");
            for f in files {
                ui.selectable_value(value, Some(f.clone()), f);
            }
            if files.is_empty() {
                ui.label(RichText::new("aucun fichier de ce type").color(color::muted()));
            }
        });
    ui.end_row();
}

fn choice<T: Copy + PartialEq>(ui: &mut Ui, name: &str, all: &[(T, &str)], value: &mut T) {
    ui.label(name);
    let now = all.iter().find(|(v, _)| v == value).map_or("", |(_, l)| l);
    egui::ComboBox::from_id_salt(("chargement", name))
        .selected_text(now)
        .width(room_for(ui))
        .show_ui(ui, |ui| {
            for (v, label) in all {
                ui.selectable_value(value, *v, *label);
            }
        });
    ui.end_row();
}

/// Réglages de l'écran.
fn form(ui: &mut Ui, c: &mut LoadingConfig, images: &[String], sounds: &[String]) {
    egui::Grid::new("chargement-allure")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            choice(ui, "Modèle", &STYLES, &mut c.style);
            pick(ui, "Barre", &mut c.accent);
            pick(ui, "Fond", &mut c.background);
            pick(ui, "Textes", &mut c.text);
            file(ui, "Logo", images, &mut c.logo);
            file(ui, "Image plein écran", images, &mut c.image);
            file(ui, "Musique", sounds, &mut c.music);
            ui.label("Titre");
            let mut title = c.title.clone().unwrap_or_default();
            let field = egui::TextEdit::singleline(&mut title)
                .hint_text("nom du jeu")
                .desired_width(room_for(ui));
            if ui.add(field).changed() {
                c.title = (!title.is_empty()).then_some(title);
            }
            ui.end_row();
            choice(ui, "Disparition", &TRANSITIONS, &mut c.transition.kind);
        });
    ui.separator();
    ui.label(RichText::new("Astuces, une par ligne").strong());
    let mut tips = c.tips.join("\n");
    let field = egui::TextEdit::multiline(&mut tips)
        .desired_rows(3)
        .hint_text("Cours avec Maj.");
    if ui.add(field).changed() {
        c.tips = if tips.is_empty() {
            Vec::new()
        } else {
            tips.split('\n').map(str::to_owned).collect()
        };
    }
    ui.add_enabled(
        !c.tips.is_empty(),
        egui::Slider::new(&mut c.tip_seconds, 2.0..=30.0)
            .step_by(0.5)
            .text("secondes par astuce"),
    );
    ui.separator();
    ui.label(RichText::new("Quand et combien de temps").strong());
    ui.checkbox(&mut c.on_scene_change, "Aussi au changement de scène");
    ui.checkbox(&mut c.press_to_play, "Attendre « Appuyer pour jouer »");
    let mut light = c.wait == Wait::Essential;
    if ui
        .checkbox(&mut light, "Laisser arriver les modèles pendant le jeu")
        .on_hover_text("Le jeu commence plus tôt ; des modèles apparaissent en jouant")
        .changed()
    {
        c.wait = if light { Wait::Essential } else { Wait::All };
    }
    let mut ask = c.missing == OnMissing::Ask;
    if ui
        .checkbox(&mut ask, "Prévenir le joueur d'un fichier absent")
        .changed()
    {
        c.missing = if ask {
            OnMissing::Ask
        } else {
            OnMissing::Continue
        };
    }
    ui.add(
        egui::Slider::new(&mut c.min_seconds, 0.0..=10.0)
            .step_by(0.5)
            .text("secondes au moins"),
    );
    ui.separator();
    ui.label(RichText::new("Étapes de vos scripts").strong())
        .on_hover_text("Un script les fait avancer : loading.step(\"monde\", 3, 10)");
    let mut gone = None;
    for (i, step) in c.steps.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut step.id).desired_width(80.0));
            ui.add(egui::TextEdit::singleline(&mut step.text).desired_width(room_for(ui) - 30.0));
            if fx::icon_button(ui, crate::icons::Icon::Trash, "Retirer l'étape").clicked() {
                gone = Some(i);
            }
        });
    }
    if let Some(i) = gone {
        c.steps.remove(i);
    }
    if ui.button("Ajouter une étape").clicked() {
        let free = (1..).map(|n| format!("etape{n}"));
        let id = free
            .into_iter()
            .find(|id| c.steps.iter().all(|s| s.id != *id));
        c.steps.push(CustomStep {
            id: id.unwrap_or_default(),
            text: "Préparation du monde".to_owned(),
        });
    }
}

impl Viewer<'_> {
    pub(super) fn loading_ui(&mut self, ui: &mut Ui) {
        let assets = self.state.assets_root.clone();
        self.ui_state.loading.follow(&assets);
        if self.ui_state.loading.name.is_empty() {
            self.ui_state.loading.name = se_mcp::game_name(&assets);
        }
        ui.label(
            RichText::new(
                "Votre jeu a déjà cet écran : sa barre suit le vrai travail (fichiers, modèles, images, sons, shaders).",
            )
            .color(color::muted()),
        );
        let wide = ui.available_width() > 760.0;
        let height = ui.available_height();
        if wide {
            ui.horizontal_top(|ui| {
                let down = egui::Layout::top_down(egui::Align::Min);
                ui.allocate_ui_with_layout(egui::vec2(350.0, height), down, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("chargement-reglages")
                        .auto_shrink(false)
                        .show(ui, |ui| self.loading_fields(ui));
                });
                ui.separator();
                ui.vertical(|ui| self.loading_picture(ui, true));
            });
        } else {
            egui::ScrollArea::vertical()
                .id_salt("chargement-etroit")
                .show(ui, |ui| {
                    self.loading_picture(ui, false);
                    ui.separator();
                    self.loading_fields(ui);
                });
        }
        self.loading_save(ui);
    }

    fn loading_fields(&mut self, ui: &mut Ui) {
        let p = &mut self.ui_state.loading;
        if !p.message.is_empty() {
            ui.label(RichText::new(&p.message).color(color::error()));
        }
        let before = p.draft.clone();
        form(ui, &mut p.draft, &p.images, &p.sounds);
        ui.separator();
        let mut export = false;
        let own = p.project.join("ui/loading.seui").is_file();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    p.draft != LoadingConfig::default(),
                    egui::Button::new("Remettre les réglages du moteur"),
                )
                .clicked()
            {
                p.draft = LoadingConfig::default();
            }
            export = ui
                .button("Dessiner mon écran")
                .on_hover_text(if own {
                    "Ouvre ui/loading.seui dans l'Éditeur d'UI"
                } else {
                    "Écrit ui/loading.seui, à modifier dans l'Éditeur d'UI"
                })
                .clicked();
        });
        if p.draft != before {
            p.changed = Some(Instant::now());
        }
        if export {
            // Un écran déjà dessiné s'ouvre tel quel.
            let made = own
                || match self.state.run_tool("loading_screen_export", json!({})) {
                    Ok(_) => true,
                    Err(e) => {
                        self.ui_state.loading.message = e;
                        false
                    }
                };
            if made {
                self.ui_state.pending_focus = Some(super::Tab::UiEditor);
            }
            self.ui_state.loading.shown = None;
        }
    }

    /// Écrit les réglages une fois la main levée.
    fn loading_save(&mut self, ui: &Ui) {
        let p = &mut self.ui_state.loading;
        let Some(since) = p.changed else { return };
        if since.elapsed() < SETTLE || ui.input(|i| i.pointer.any_down()) {
            ui.ctx().request_repaint_after(SETTLE);
            return;
        }
        p.changed = None;
        let fields = |c: &LoadingConfig| serde_json::to_value(c).unwrap_or_default();
        let (new, old) = (fields(&p.draft), fields(&p.saved));
        let (Some(new), Some(old)) = (new.as_object(), old.as_object()) else {
            return;
        };
        // Seuls les champs changés : le journal reste lisible.
        let mut args: serde_json::Map<String, Value> = new
            .iter()
            .filter(|(k, v)| old.get(*k) != Some(v))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for k in old.keys().filter(|k| !new.contains_key(*k)) {
            args.insert(k.clone(), Value::Null);
        }
        if args.is_empty() {
            return;
        }
        match self
            .state
            .run_tool("loading_screen_set", Value::Object(args))
        {
            Ok(_) => {
                let p = &mut self.ui_state.loading;
                p.saved = p.draft.clone();
                p.message.clear();
                // Le fichier vient d'être écrit d'ici.
                p.written = std::fs::metadata(p.project.join(CONFIG_FILE))
                    .and_then(|m| m.modified())
                    .ok();
            }
            Err(e) => self.ui_state.loading.message = e,
        }
    }

    fn loading_picture(&mut self, ui: &mut Ui, wide: bool) {
        let reading = Reading::of(&self.state.engine.world);
        let p = &mut self.ui_state.loading;
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("chargement-moment")
                .selected_text(MOMENTS[p.moment].0)
                .show_ui(ui, |ui| {
                    for (i, (label, _, _)) in MOMENTS.iter().enumerate() {
                        ui.selectable_value(&mut p.moment, i, *label);
                    }
                });
            if p.playing.is_some() {
                if ui.button("Arrêter l'attente").clicked() {
                    p.playing = None;
                }
            } else if ui.button("Voir une attente").clicked() {
                p.playing = Some(Instant::now());
            }
            let mut percent = (p.share * 100.0).round();
            let bar = egui::Slider::new(&mut percent, 0.0..=100.0)
                .suffix(" %")
                .fixed_decimals(0)
                .text("avancement");
            if ui.add(bar).changed() {
                p.playing = None;
                p.share = percent / 100.0;
            }
        });
        let (share, failure) = p.now();
        let moving = p.playing.is_some();
        if let Some(image) = p.studio.as_mut().and_then(LoadingStudio::take) {
            match image {
                Ok(image) => {
                    let size = [image.width() as usize, image.height() as usize];
                    let image = egui::ColorImage::from_rgba_unmultiplied(size, image.rgba());
                    let options = egui::TextureOptions::LINEAR;
                    match &mut p.picture {
                        Some(picture) => picture.set(image, options),
                        None => {
                            let name = "chargement-apercu";
                            p.picture = Some(ui.ctx().load_texture(name, image, options));
                        }
                    }
                }
                Err(e) => p.message = e,
            }
        }
        let wanted = (p.draft.clone(), share, p.moment);
        let late = p.drawn.is_none_or(|t| t.elapsed() >= FRAME);
        let busy = p.studio.as_ref().is_some_and(LoadingStudio::busy);
        if !busy && late && p.shown.as_ref() != Some(&wanted) && p.draft.validate().is_ok() {
            if p.studio.is_none() {
                match LoadingStudio::new(PICTURE) {
                    Ok(studio) => p.studio = Some(studio),
                    Err(e) => p.message = e.to_string(),
                }
            }
            let look = LoadingLook {
                config: p.draft.clone(),
                name: p.name.clone(),
            };
            let mut preview = LoadingPreview::sample(look, share, failure);
            preview.seconds = share * SLOW;
            match (reading, &mut p.studio) {
                (Ok(reading), Some(studio)) => studio.draw(&p.project, preview, reading),
                (Err(e), _) => p.message = e,
                _ => {}
            }
            p.shown = Some(wanted);
            p.drawn = Some(Instant::now());
        }
        let room = ui.clip_rect().right() - ui.cursor().left() - 8.0;
        let shape = PICTURE.0 as f32 / PICTURE.1 as f32;
        // Entière dans un panneau bas ; dans une colonne étroite, la page défile.
        let tall = if wide {
            ui.available_height() * shape
        } else {
            f32::INFINITY
        };
        let room = room.min(tall).clamp(120.0, PICTURE.0 as f32);
        let size = egui::vec2(room, room / shape);
        if let Some(picture) = &p.picture {
            ui.add(egui::Image::new((picture.id(), size)).corner_radius(6.0));
        } else {
            ui.add_sized(size, egui::Spinner::new());
        }
        if moving || p.studio.as_ref().is_some_and(LoadingStudio::busy) {
            ui.ctx().request_repaint_after(FRAME);
        }
    }
}
