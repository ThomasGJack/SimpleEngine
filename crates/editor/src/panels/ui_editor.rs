//! Panneau « Éditeur d'UI » (phase 56) : écrans `.seui` du projet (`assets/ui/`), aperçu exact
//! de la mise en page du jeu (même moteur `se_ui`), sélection d'un widget au clic, essai à la
//! manette (flèches, Entrée, Échap dans l'aperçu) et édition du document JSON. Chaque
//! enregistrement est une commande `WriteFile` annulable ; le jeu recharge l'écran à chaud.
//! L'IA fait la même chose avec `ui_get_screen` / `ui_write_screen` / `ui_input`.

use egui::{Color32, CornerRadius, RichText, Sense, Stroke, Ui};
use se_command::Command;
use se_ui::{DrawCmd, Font, ScreenDoc, Theme, UiFlow, UiInput};

use super::Viewer;
use crate::state::Severity;
use crate::theme::{self, color};

/// État du panneau (dans `EditorUi`).
#[derive(Default)]
pub struct UiEditorPanel {
    flow: Option<UiFlow>,
    load_error: Option<String>,
    screen: Option<String>,
    selected: Option<String>,
    buffer: String,
    base: String,
    new_name: String,
    last_scan: Option<std::time::Instant>,
}

const SIZE: glam::Vec2 = glam::Vec2::new(1280.0, 720.0);

fn color32(c: [f32; 4]) -> Color32 {
    egui::Rgba::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]).into()
}

fn template(name: &str) -> String {
    format!(
        r##"{{
  "version": 1,
  "name": "{name}",
  "focus": "{name}.ok",
  "root": {{ "type": "panel", "align": "center", "justify": "center", "background": "#0c0d10@0.6",
    "children": [ {{ "type": "panel", "padding": 28, "gap": 10, "background": "panel", "radius": 16, "border": "border",
      "children": [
        {{ "type": "text", "text": "Nouvel écran", "size": 28 }},
        {{ "type": "setting", "text": "Volume", "control": {{ "type": "slider", "id": "{name}.volume", "value": 80, "step": 5, "suffix": " %" }} }},
        {{ "type": "button", "id": "{name}.ok", "text": "Valider", "action": "back", "variant": "primary", "width": 320 }}
      ] }} ] }}
}}
"##
    )
}

impl Viewer<'_> {
    fn ui_editor_load(&mut self) {
        let p = &mut self.ui_state.ui_editor;
        let dir = self.state.assets_root.join("ui");
        if p.flow.is_none() && p.load_error.is_none() {
            let _ = std::fs::create_dir_all(&dir);
            let font = Font::for_project(&self.state.assets_root);
            match font.and_then(|f| UiFlow::new(&dir, f, Theme::forge_doux())) {
                Ok(flow) => p.flow = Some(flow),
                Err(e) => p.load_error = Some(e.to_string()),
            }
        }
        // Relit les fichiers modifiés (par l'IA, undo, un autre éditeur) deux fois par seconde.
        if p.last_scan.is_none_or(|t| t.elapsed().as_millis() > 500) {
            p.last_scan = Some(std::time::Instant::now());
            if let Some(flow) = &mut p.flow
                && let Ok(changed) = flow.scan()
                && p.screen.as_ref().is_some_and(|s| changed.contains(s))
                && p.buffer == p.base
            {
                p.base.clear();
            }
        }
    }

    fn ui_editor_select_screen(&mut self, name: &str) {
        let p = &mut self.ui_state.ui_editor;
        if let Some(flow) = &mut p.flow {
            match flow.reset(name) {
                Ok(()) => {
                    p.screen = Some(name.to_owned());
                    p.selected = None;
                    p.base.clear();
                }
                Err(e) => self.state.say(Severity::Error, e.to_string()),
            }
        }
    }

    fn ui_editor_write(&mut self, name: &str, text: String) {
        let path = self
            .state
            .assets_root
            .join("ui")
            .join(format!("{name}.seui"));
        self.state.execute(Command::WriteFile {
            path: path.to_string_lossy().into_owned(),
            contents: Some(text.into_bytes()),
        });
        // Rechargement immédiat (sans attendre le balayage).
        self.ui_state.ui_editor.last_scan = None;
    }

    #[allow(clippy::too_many_lines)]
    pub(super) fn ui_editor_ui(&mut self, ui: &mut Ui) {
        self.ui_editor_load();
        if let Some(e) = &self.ui_state.ui_editor.load_error {
            ui.label(RichText::new(e).color(color::error()));
            return;
        }
        let screens = self
            .ui_state
            .ui_editor
            .flow
            .as_ref()
            .map(UiFlow::screens)
            .unwrap_or_default();
        if self.ui_state.ui_editor.screen.is_none()
            && let Some(first) = screens.first().cloned()
        {
            self.ui_editor_select_screen(&first);
        }
        // Le document suit le fichier tant qu'il n'est pas modifié dans le panneau.
        {
            let p = &mut self.ui_state.ui_editor;
            if let (Some(flow), Some(name)) = (&p.flow, &p.screen)
                && p.base.is_empty()
                && let Ok(doc) = flow.doc(name)
            {
                p.base = serde_json::to_string_pretty(doc).unwrap_or_default();
                p.buffer.clone_from(&p.base);
            }
        }
        ui.horizontal_top(|ui| {
            // --- Liste des écrans ---
            ui.vertical(|ui| {
                ui.set_width(170.0);
                ui.label(RichText::new("ÉCRANS").color(color::muted()).small());
                egui::ScrollArea::vertical()
                    .id_salt("ui_screens")
                    .max_height(ui.available_height() - 70.0)
                    .show(ui, |ui| {
                        for name in &screens {
                            let selected = self.ui_state.ui_editor.screen.as_ref() == Some(name);
                            if ui
                                .add(
                                    egui::Button::selectable(selected, RichText::new(name).monospace())
                                        .min_size(egui::vec2(160.0, 22.0)),
                                )
                                .clicked()
                            {
                                self.ui_editor_select_screen(name);
                            }
                        }
                    });
                ui.add(
                    egui::TextEdit::singleline(&mut self.ui_state.ui_editor.new_name)
                        .hint_text("nom.du.nouvel.ecran")
                        .desired_width(160.0),
                );
                if ui.button("+ Écran").clicked() {
                    let name = self.ui_state.ui_editor.new_name.trim().to_owned();
                    if name.is_empty() || screens.contains(&name) {
                        self.state.say(
                            Severity::Warn,
                            format!("nom d'écran « {name} » vide ou déjà pris ; écrans : {}", screens.join(", ")),
                        );
                    } else {
                        self.ui_editor_write(&name, template(&name));
                        self.ui_state.ui_editor.screen = None;
                        self.ui_state.ui_editor.new_name.clear();
                    }
                }
            });
            ui.separator();
            // --- Aperçu ---
            let avail = ui.available_size();
            let preview_w = (avail.x - 330.0).max(320.0);
            let scale = (preview_w / SIZE.x).min((avail.y - 30.0).max(180.0) / SIZE.y);
            ui.vertical(|ui| {
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(SIZE.x * scale, SIZE.y * scale), Sense::click());
                let painter = ui.painter_at(rect);
                painter.rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(0x3f, 0x7a, 0x44));
                let p = &mut self.ui_state.ui_editor;
                let Some(flow) = p.flow.as_mut() else { return };
                // Essai à la manette dans l'aperçu (survol) : flèches, Entrée, Échap.
                let input = if response.hovered() {
                    ui.input(|i| UiInput {
                        up: i.key_pressed(egui::Key::ArrowUp),
                        down: i.key_pressed(egui::Key::ArrowDown),
                        left: i.key_pressed(egui::Key::ArrowLeft),
                        right: i.key_pressed(egui::Key::ArrowRight),
                        accept: i.key_pressed(egui::Key::Enter),
                        back: i.key_pressed(egui::Key::Escape),
                        pointer: None,
                        click: false,
                    })
                } else {
                    UiInput::default()
                };
                let _ = flow.frame(&input, SIZE);
                let to_screen = |r: &se_ui::Rect| {
                    egui::Rect::from_min_size(
                        rect.min + egui::vec2(r.x * scale, r.y * scale),
                        egui::vec2(r.w * scale, r.h * scale),
                    )
                };
                for layer in flow.visible() {
                    for cmd in layer.draw_list() {
                        match cmd {
                            DrawCmd::Rect { rect: r, color: c } => {
                                painter.rect_filled(to_screen(&r), CornerRadius::ZERO, color32(c));
                            }
                            DrawCmd::RoundRect { rect: r, color: c, radius } => {
                                painter.rect_filled(
                                    to_screen(&r),
                                    CornerRadius::same((radius * scale).round().clamp(0.0, 255.0) as u8),
                                    color32(c),
                                );
                            }
                            DrawCmd::Text { rect: r, text, size, color: c } => {
                                painter.text(
                                    to_screen(&r).left_center(),
                                    egui::Align2::LEFT_CENTER,
                                    text,
                                    egui::FontId::proportional((size * scale).max(4.0)),
                                    color32(c),
                                );
                            }
                            DrawCmd::Paragraph { rect: r, text, size, color: c, wrap, .. } => {
                                let zone = to_screen(&r);
                                let base = egui::TextFormat {
                                    font_id: egui::FontId::proportional((size * scale).max(4.0)),
                                    color: color32(c),
                                    ..Default::default()
                                };
                                let mut job = egui::text::LayoutJob::default();
                                for span in &text.spans {
                                    let mut format = base.clone();
                                    if let Some([r, g, b]) = span.color {
                                        format.color = egui::Color32::from_rgb(r, g, b);
                                    }
                                    if span.underline {
                                        format.underline = Stroke::new(1.0, format.color);
                                    }
                                    // L'aperçu montre les icônes par un carré.
                                    let shown = if span.icon.is_some() { "▣" } else { &span.text };
                                    job.append(shown, 0.0, format);
                                }
                                if wrap {
                                    job.wrap.max_width = zone.width() + 1.0;
                                }
                                let galley = painter.layout_job(job);
                                painter.galley(zone.min, galley, color32(c));
                            }
                            // Le monde n'est montré que dans le jeu : ici, le cadre de la carte.
                            DrawCmd::Picture { .. } => {}
                            DrawCmd::Shape { center, size, rotation, color: c } => {
                                let (sin, cos) = rotation.sin_cos();
                                let half = size * 0.5;
                                let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                                    .map(|(x, y)| {
                                        let (x, y) = (half.x * x, half.y * y);
                                        let p = center + glam::Vec2::new(x * cos - y * sin, x * sin + y * cos);
                                        rect.min + egui::vec2(p.x * scale, p.y * scale)
                                    });
                                painter.add(egui::Shape::convex_polygon(
                                    corners.to_vec(),
                                    color32(c),
                                    Stroke::NONE,
                                ));
                            }
                            DrawCmd::Arc { center, radius, width, start, sweep, color: c } => {
                                let middle = radius - width * 0.5;
                                // Un segment tous les 4 degrés environ.
                                let count = (sweep.abs() / 0.07).ceil().max(1.0) as u32;
                                let points = (0..=count)
                                    .map(|i| {
                                        let a = start + sweep * i as f32 / count as f32;
                                        let p = center + glam::Vec2::new(a.sin(), -a.cos()) * middle;
                                        rect.min + egui::vec2(p.x * scale, p.y * scale)
                                    })
                                    .collect();
                                painter.add(egui::Shape::line(
                                    points,
                                    Stroke::new((width * scale).max(1.0), color32(c)),
                                ));
                            }
                            DrawCmd::Image { rect: r, path, .. } => {
                                painter.rect_stroke(
                                    to_screen(&r),
                                    CornerRadius::same(2),
                                    Stroke::new(1.0, color::muted()),
                                    egui::StrokeKind::Inside,
                                );
                                painter.text(
                                    to_screen(&r).center(),
                                    egui::Align2::CENTER_CENTER,
                                    path,
                                    egui::FontId::monospace(9.0),
                                    color::muted(),
                                );
                            }
                        }
                    }
                }
                let infos = flow.top().map(se_ui::Ui::widgets_info).unwrap_or_default();
                // Clic : sélectionne le plus petit widget identifié sous le pointeur.
                if response.clicked()
                    && let Some(pos) = response.interact_pointer_pos()
                {
                    let v = (pos - rect.min) / scale;
                    p.selected = infos
                        .iter()
                        .filter(|w| {
                            let [x, y, w2, h] = w.rect;
                            v.x >= x && v.y >= y && v.x <= x + w2 && v.y <= y + h
                        })
                        .min_by(|a, b| (a.rect[2] * a.rect[3]).total_cmp(&(b.rect[2] * b.rect[3])))
                        .and_then(|w| w.key.clone());
                }
                if let Some(sel) = &p.selected
                    && let Some(w) = infos.iter().find(|w| w.key.as_ref() == Some(sel))
                {
                    let [x, y, w2, h] = w.rect;
                    painter.rect_stroke(
                        to_screen(&se_ui::Rect { x, y, w: w2, h }).expand(2.0),
                        CornerRadius::same(4),
                        Stroke::new(2.0, Color32::from_rgb(0x6f, 0xa8, 0xff)),
                        egui::StrokeKind::Outside,
                    );
                }
                ui.label(
                    RichText::new(format!(
                        "Pile : {} · survol + flèches / Entrée / Échap = essai manette · clic = sélection",
                        flow.stack().join(" › ")
                    ))
                    .color(color::muted())
                    .small(),
                );
            });
            ui.separator();
            // --- Propriétés + document ---
            ui.vertical(|ui| {
                ui.set_width(300.0);
                let p = &mut self.ui_state.ui_editor;
                ui.label(RichText::new("WIDGET").color(color::muted()).small());
                let info = p.selected.as_ref().and_then(|sel| {
                    p.flow
                        .as_ref()
                        .and_then(|f| f.top())
                        .and_then(|u| u.widgets_info().into_iter().find(|w| w.key.as_ref() == Some(sel)))
                });
                match info {
                    Some(w) => {
                        egui::Grid::new("ui_widget_props").num_columns(2).show(ui, |ui| {
                            ui.label("Identifiant");
                            ui.label(RichText::new(w.key.clone().unwrap_or_default()).monospace().color(color::accent()));
                            ui.end_row();
                            ui.label("Type");
                            ui.label(w.kind);
                            ui.end_row();
                            ui.label("Valeur");
                            ui.label(RichText::new(w.value.to_string()).monospace());
                            ui.end_row();
                            if let Some(a) = &w.action {
                                ui.label("Action");
                                ui.label(RichText::new(a).monospace());
                                ui.end_row();
                            }
                        });
                    }
                    None => {
                        ui.label(RichText::new("Clique un widget dans l'aperçu").color(color::muted()));
                    }
                }
                ui.add_space(8.0);
                ui.label(RichText::new("DOCUMENT .SEUI").color(color::muted()).small());
                let changed = p.buffer != p.base;
                let parsed = ScreenDoc::parse(&p.buffer, "éditeur d'UI");
                egui::ScrollArea::vertical()
                    .id_salt("ui_doc")
                    .max_height(ui.available_height() - 60.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut p.buffer)
                                .code_editor()
                                .desired_width(f32::INFINITY),
                        );
                    });
                let mut write = None;
                if changed {
                    match &parsed {
                        Ok(doc) => {
                            ui.horizontal(|ui| {
                                if theme::accent_button(ui, "Enregistrer l'écran").clicked() {
                                    write = Some((doc.name.clone(), format!("{}\n", p.buffer.trim_end())));
                                }
                                if ui.button("Annuler les modifications").clicked() {
                                    p.buffer.clone_from(&p.base);
                                }
                            });
                        }
                        Err(e) => {
                            ui.label(RichText::new(e.to_string()).color(color::error()).small());
                        }
                    }
                }
                if let Some((name, text)) = write {
                    self.ui_editor_write(&name, text);
                    self.ui_state.ui_editor.base.clear();
                }
            });
        });
    }
}
