//! Panneau « Pixel art » : édition d'un `.sesprite` (outils, palette, calques, frames, pelure
//! d'oignon, aperçu animé). Chaque trait terminé devient une commande annulable qui réécrit le
//! sprite, sa spritesheet et son `.seanim` : le jeu les recharge à chaud. Les modifications
//! faites par l'IA (MCP) ou par undo/redo sont relues automatiquement.

use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2 as EVec2};
use se_pixel::{Canvas, PixelEditor, Rgba, SpriteDoc, Tool};

use super::Viewer;
use crate::state::Severity;
use crate::theme::{self, color};

/// État du panneau (dans `EditorUi`).
pub struct PixelPanel {
    /// Sprite ouvert.
    pub editor: Option<PixelEditor>,
    texture: Option<egui::TextureHandle>,
    shown: Option<Canvas>,
    zoom: f32,
    new_path: String,
    new_size: [u32; 2],
    new_frames: usize,
    last_frame: Option<std::time::Instant>,
    /// Dernier déplacement du sprite ouvert.
    trail: crate::folders::Trail,
    /// Afficher l'onglet au prochain dessin (sprite ouvert depuis Assets).
    pub focus_tab: bool,
}

impl Default for PixelPanel {
    fn default() -> Self {
        Self {
            editor: None,
            texture: None,
            shown: None,
            zoom: 0.0,
            new_path: "sprites/nouveau.sesprite".to_owned(),
            new_size: [32, 32],
            new_frames: 4,
            last_frame: None,
            trail: crate::folders::Trail::default(),
            focus_tab: false,
        }
    }
}

fn to_color32(c: Rgba) -> Color32 {
    let [r, g, b, a] = c.0;
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

fn from_color32(c: Color32) -> Rgba {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Rgba([r, g, b, a])
}

fn color_image(canvas: &Canvas) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied(
        [canvas.width() as usize, canvas.height() as usize],
        &canvas.to_rgba(),
    )
}

impl Viewer<'_> {
    /// Exécute la commande produite par l'éditeur pixel art dans l'historique partagé.
    fn pixel_apply(&mut self, result: Result<Option<se_command::Command>, se_pixel::PixelError>) {
        match result {
            Ok(Some(command)) => {
                self.state.execute(command);
                if let Some(ed) = self.ui_state.pixel.editor.as_mut() {
                    ed.mark_written();
                }
            }
            Ok(None) => {}
            Err(e) => self.state.say(Severity::Error, format!("pixel art : {e}")),
        }
    }

    pub(super) fn pixel_open(&mut self, rel: &str) {
        match PixelEditor::open(&self.state.assets_root, rel) {
            Ok(ed) => {
                self.ui_state.pixel.editor = Some(ed);
                self.ui_state.pixel.shown = None;
                self.ui_state.pixel.zoom = 0.0;
                self.state
                    .say(Severity::Info, format!("pixel art : « {rel} » ouvert"));
            }
            Err(e) => self.state.say(Severity::Error, format!("pixel art : {e}")),
        }
    }

    pub(super) fn pixel_ui(&mut self, ui: &mut Ui) {
        let dt = self
            .ui_state
            .pixel
            .last_frame
            .replace(std::time::Instant::now())
            .map_or(0.0, |t| t.elapsed().as_secs_f64());
        if let Some(ed) = self.ui_state.pixel.editor.as_mut() {
            let open = ed.assets_root.join(&ed.path);
            if let Some(now) = self.ui_state.pixel.trail.follow(&ed.assets_root, &open)
                && let Ok(rel) = now.strip_prefix(&ed.assets_root)
            {
                ed.path = rel.to_string_lossy().replace('\\', "/");
            }
            ed.reload_if_changed();
            if ed.playing {
                ed.play_time += dt;
                ui.ctx().request_repaint();
            }
        }
        self.pixel_file_bar(ui);
        if self.ui_state.pixel.editor.is_none() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(
                        "Aucun sprite ouvert. Double-cliquez un .sesprite dans Fichiers, ou créez-en un ci-dessus.\nL'IA peut aussi dessiner par MCP (sprite_create, sprite_draw…) : le panneau suit ses modifications.",
                    )
                    .color(color::muted()),
                );
            });
            return;
        }
        self.pixel_toolbar(ui);
        ui.separator();
        // Disposition fixe : colonne à gauche, frames en bas, canevas au centre.
        let full = ui.available_rect_before_wrap();
        let side_w = 200.0_f32.min(full.width() * 0.3);
        let frames_h = 104.0_f32.min(full.height() * 0.4);
        let side = Rect::from_min_max(full.min, Pos2::new(full.min.x + side_w, full.max.y));
        let frames =
            Rect::from_min_max(Pos2::new(side.max.x + 8.0, full.max.y - frames_h), full.max);
        let canvas = Rect::from_min_max(
            Pos2::new(side.max.x + 8.0, full.min.y),
            Pos2::new(full.max.x, frames.min.y - 6.0),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(side), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("pixel-side")
                .auto_shrink(false)
                .show(ui, |ui| self.pixel_side(ui));
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(canvas), |ui| {
            self.pixel_canvas(ui);
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(frames), |ui| {
            self.pixel_frames(ui);
        });
        ui.allocate_rect(full, Sense::hover());
    }

    fn pixel_file_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let p = &mut self.ui_state.pixel;
            if let Some(ed) = &p.editor {
                ui.label(RichText::new(&ed.path).monospace().color(color::accent()));
                ui.label(
                    RichText::new(format!(
                        "{}×{} · {} frame(s) · {} calque(s)",
                        ed.doc.width(),
                        ed.doc.height(),
                        ed.doc.frames.len(),
                        ed.doc.layers.len()
                    ))
                    .color(color::muted())
                    .small(),
                );
                ui.separator();
            }
            ui.label(RichText::new("Nouveau").color(color::muted()).small());
            ui.add(egui::TextEdit::singleline(&mut p.new_path).desired_width(170.0));
            ui.add(
                egui::DragValue::new(&mut p.new_size[0])
                    .range(1..=256)
                    .suffix(" px"),
            );
            ui.label("×");
            ui.add(
                egui::DragValue::new(&mut p.new_size[1])
                    .range(1..=256)
                    .suffix(" px"),
            );
            ui.add(
                egui::DragValue::new(&mut p.new_frames)
                    .range(1..=64)
                    .suffix(" fr."),
            );
            if ui.button("Créer").clicked() {
                let rel = p.new_path.replace('\\', "/");
                let size = p.new_size;
                let frames = p.new_frames;
                if !rel.ends_with(".sesprite") {
                    self.state.say(
                        Severity::Error,
                        "pixel art : le chemin doit finir par .sesprite",
                    );
                } else if self.state.assets_root.join(&rel).exists() {
                    self.pixel_open(&rel);
                } else {
                    match SpriteDoc::new(size[0], size[1], frames) {
                        Ok(doc) => {
                            let mut ed =
                                PixelEditor::new_sprite(self.state.assets_root.clone(), &rel, doc);
                            let cmd = ed.commit("nouveau sprite");
                            self.ui_state.pixel.editor = Some(ed);
                            self.ui_state.pixel.shown = None;
                            self.ui_state.pixel.zoom = 0.0;
                            self.pixel_apply(cmd);
                        }
                        Err(e) => self.state.say(Severity::Error, format!("pixel art : {e}")),
                    }
                }
            }
        });
    }

    fn pixel_toolbar(&mut self, ui: &mut Ui) {
        let Some(ed) = self.ui_state.pixel.editor.as_mut() else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            for tool in Tool::ALL {
                let text = format!("{} ({})", tool.label(), tool.shortcut());
                if ui.selectable_label(ed.tool == tool, text).clicked() {
                    ed.tool = tool;
                }
            }
            ui.separator();
            ui.toggle_value(&mut ed.symmetry.mirror_x, "Symétrie X");
            ui.toggle_value(&mut ed.symmetry.mirror_y, "Symétrie Y");
            ui.toggle_value(&mut ed.onion, "Pelure d'oignon");
            ui.separator();
            let label = if ed.playing {
                "Arrêter l'aperçu"
            } else {
                "Lire l'animation"
            };
            if ui.button(label).clicked() {
                ed.playing = !ed.playing;
            }
        });
        // Raccourcis des outils quand le pointeur survole le panneau.
        if ui.ui_contains_pointer() && !ui.ctx().egui_wants_keyboard_input() {
            ui.input(|i| {
                for tool in Tool::ALL {
                    let key = egui::Key::from_name(&tool.shortcut().to_string());
                    if key.is_some_and(|k| i.key_pressed(k) && i.modifiers.is_none()) {
                        ed.tool = tool;
                    }
                }
            });
        }
    }

    fn pixel_side(&mut self, ui: &mut Ui) {
        let mut action = None;
        {
            let Some(ed) = self.ui_state.pixel.editor.as_mut() else {
                return;
            };
            theme::section(ui, "Couleurs");
            ui.horizontal(|ui| {
                let mut c = to_color32(ed.primary);
                if ui.color_edit_button_srgba(&mut c).changed() {
                    ed.primary = from_color32(c);
                }
                let mut c = to_color32(ed.secondary);
                if ui.color_edit_button_srgba(&mut c).changed() {
                    ed.secondary = from_color32(c);
                }
                ui.label(RichText::new(ed.primary.to_hex()).monospace().small());
            });
            ui.label(
                RichText::new(format!(
                    "Palette « {} » (clic gauche / droit)",
                    ed.palette.name
                ))
                .color(color::muted())
                .small(),
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = EVec2::splat(3.0);
                for c in ed.palette.colors.clone() {
                    let (rect, r) = ui.allocate_exact_size(EVec2::splat(18.0), Sense::click());
                    ui.painter().rect_filled(rect, 3.0, to_color32(c));
                    if c == ed.primary {
                        ui.painter().rect_stroke(
                            rect,
                            3.0,
                            Stroke::new(2.0, color::accent()),
                            egui::StrokeKind::Outside,
                        );
                    }
                    if r.clicked() {
                        ed.primary = c;
                    }
                    if r.secondary_clicked() {
                        ed.secondary = c;
                    }
                    r.on_hover_text(c.to_hex());
                }
            });
            ui.add_space(8.0);
            theme::section(ui, "Calques");
            let mut changed = false;
            let mut changing = false;
            for i in (0..ed.doc.layers.len()).rev() {
                ui.horizontal(|ui| {
                    let layer = &mut ed.doc.layers[i];
                    changed |= ui.checkbox(&mut layer.visible, "").changed();
                    if ui.selectable_label(ed.layer == i, &layer.name).clicked() {
                        ed.layer = i;
                    }
                });
                if ed.layer == i {
                    let r = ui.add(
                        egui::Slider::new(&mut ed.doc.layers[i].opacity, 0..=255).text("opacité"),
                    );
                    changing |= r.dragged();
                    changed |= r.drag_stopped() || (r.changed() && !r.dragged());
                }
            }
            if changed && !changing {
                action = Some(("calque modifié", None));
            }
            if ui.button("+ Calque").clicked() {
                action = Some(("", Some(0)));
            }
            ui.add_space(8.0);
            theme::section(ui, "Aperçu");
            let frame = if ed.playing {
                ed.playing_frame()
            } else {
                ed.frame
            };
            if let Ok(img) = ed.doc.flatten(frame) {
                let tex = ui.ctx().load_texture(
                    "pixel-preview",
                    color_image(&img),
                    egui::TextureOptions::NEAREST,
                );
                let s = 96.0 / img.height().max(img.width()) as f32;
                ui.image((
                    tex.id(),
                    EVec2::new(img.width() as f32 * s, img.height() as f32 * s),
                ));
            }
        }
        match action {
            Some((what, None)) => {
                let r = self
                    .ui_state
                    .pixel
                    .editor
                    .as_mut()
                    .map(|ed| ed.commit(what));
                if let Some(r) = r {
                    self.pixel_apply(r);
                }
            }
            Some((_, Some(_))) => {
                let r = self
                    .ui_state
                    .pixel
                    .editor
                    .as_mut()
                    .map(PixelEditor::add_layer);
                if let Some(r) = r {
                    self.pixel_apply(r);
                }
            }
            None => {}
        }
    }

    fn pixel_canvas(&mut self, ui: &mut Ui) {
        let p = &mut self.ui_state.pixel;
        let Some(ed) = p.editor.as_mut() else {
            return;
        };
        let display = ed.display();
        if p.shown.as_ref() != Some(&display) || p.texture.is_none() {
            let image = color_image(&display);
            match p.texture.as_mut() {
                Some(t) => t.set(image, egui::TextureOptions::NEAREST),
                None => {
                    p.texture = Some(ui.ctx().load_texture(
                        "pixel-canvas",
                        image,
                        egui::TextureOptions::NEAREST,
                    ));
                }
            }
            p.shown = Some(display.clone());
        }
        let (w, h) = (display.width() as f32, display.height() as f32);
        let avail = ui.available_size();
        if p.zoom <= 0.0 {
            p.zoom = ((avail.x / w).min(avail.y / h) * 0.9)
                .floor()
                .clamp(1.0, 64.0);
        }
        let (response, painter) = ui.allocate_painter(avail, Sense::click_and_drag());
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                p.zoom = (p.zoom * (1.0 + scroll * 0.004)).clamp(1.0, 64.0);
            }
        }
        let size = EVec2::new(w * p.zoom, h * p.zoom);
        let rect = Rect::from_center_size(response.rect.center(), size);
        painter.rect_filled(response.rect, 0.0, color::viewport());
        // Damier : la transparence se voit.
        let cell = (p.zoom * 2.0).max(8.0);
        let (cols, rows) = ((size.x / cell).ceil() as i32, (size.y / cell).ceil() as i32);
        for y in 0..rows {
            for x in 0..cols {
                let c = if (x + y) % 2 == 0 {
                    Color32::from_rgb(58, 60, 66)
                } else {
                    Color32::from_rgb(44, 46, 51)
                };
                let min = rect.min + EVec2::new(x as f32 * cell, y as f32 * cell);
                let r = Rect::from_min_max(min, (min + EVec2::splat(cell)).min(rect.max));
                painter.rect_filled(r, 0.0, c);
            }
        }
        if let Some(tex) = &p.texture {
            painter.image(
                tex.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        if p.zoom >= 8.0 {
            let grid = Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 18));
            for x in 0..=display.width() {
                let px = rect.min.x + x as f32 * p.zoom;
                painter.line_segment([Pos2::new(px, rect.min.y), Pos2::new(px, rect.max.y)], grid);
            }
            for y in 0..=display.height() {
                let py = rect.min.y + y as f32 * p.zoom;
                painter.line_segment([Pos2::new(rect.min.x, py), Pos2::new(rect.max.x, py)], grid);
            }
        }
        painter.rect_stroke(
            rect,
            0.0,
            Stroke::new(1.0, color::border()),
            egui::StrokeKind::Outside,
        );
        let zoom = p.zoom;
        let to_pixel = |pos: Pos2| -> (i32, i32) {
            let d = (pos - rect.min) / zoom;
            (d.x.floor() as i32, d.y.floor() as i32)
        };
        if let Some(pos) = response.hover_pos() {
            let (x, y) = to_pixel(pos);
            if x >= 0 && y >= 0 && (x as f32) < w && (y as f32) < h {
                let r = Rect::from_min_size(
                    rect.min + EVec2::new(x as f32 * zoom, y as f32 * zoom),
                    EVec2::splat(zoom),
                );
                painter.rect_stroke(
                    r,
                    0.0,
                    Stroke::new(1.0, color::accent()),
                    egui::StrokeKind::Inside,
                );
                painter.text(
                    response.rect.left_bottom() + EVec2::new(6.0, -6.0),
                    egui::Align2::LEFT_BOTTOM,
                    format!("{x}, {y} · zoom ×{zoom:.0}"),
                    egui::FontId::monospace(11.0),
                    color::muted(),
                );
            }
        }
        let pressed = ui.input(|i| {
            (
                i.pointer.button_pressed(egui::PointerButton::Primary),
                i.pointer.button_pressed(egui::PointerButton::Secondary),
                i.pointer.any_released(),
            )
        });
        let mut command = None;
        if let Some(pos) = response.interact_pointer_pos() {
            let (x, y) = to_pixel(pos);
            if (pressed.0 || pressed.1) && !ed.is_drawing() && response.contains_pointer() {
                ed.pointer_down(x, y, pressed.1);
            } else if ed.is_drawing() {
                ed.pointer_move(x, y);
            }
        }
        if pressed.2 && ed.is_drawing() {
            command = Some(ed.pointer_up());
        }
        if let Some(c) = command {
            self.pixel_apply(c);
        }
    }

    fn pixel_frames(&mut self, ui: &mut Ui) {
        let mut action: Option<u8> = None;
        {
            let Some(ed) = self.ui_state.pixel.editor.as_mut() else {
                return;
            };
            ui.horizontal(|ui| {
                theme::section(ui, "Frames");
                if ui
                    .small_button("+ Frame")
                    .on_hover_text("Copie de la frame courante")
                    .clicked()
                {
                    action = Some(0);
                }
                if ui.small_button("− Frame").clicked() {
                    action = Some(1);
                }
                let frame = ed.frame;
                if let Some(f) = ed.doc.frames.get_mut(frame) {
                    let r = ui.add(
                        egui::DragValue::new(&mut f.duration_ms)
                            .range(1..=10_000)
                            .suffix(" ms"),
                    );
                    if r.drag_stopped() || r.lost_focus() {
                        action = Some(2);
                    }
                }
            });
            egui::ScrollArea::horizontal().show(ui, |ui| {
                ui.horizontal(|ui| {
                    let playing = ed.playing.then(|| ed.playing_frame());
                    for i in 0..ed.doc.frames.len() {
                        let Ok(img) = ed.doc.flatten(i) else { continue };
                        let tex = ui.ctx().load_texture(
                            format!("pixel-frame-{i}"),
                            color_image(&img),
                            egui::TextureOptions::NEAREST,
                        );
                        let s = 56.0 / img.height().max(img.width()) as f32;
                        let selected = ed.frame == i || playing == Some(i);
                        let r = ui
                            .vertical(|ui| {
                                let r = ui.add(
                                    egui::Button::image((
                                        tex.id(),
                                        EVec2::new(img.width() as f32 * s, img.height() as f32 * s),
                                    ))
                                    .selected(selected),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "{i} · {} ms",
                                        ed.doc.frames[i].duration_ms
                                    ))
                                    .small()
                                    .color(color::muted()),
                                );
                                r
                            })
                            .inner;
                        if r.clicked() {
                            ed.frame = i;
                        }
                    }
                });
            });
        }
        let r = self.ui_state.pixel.editor.as_mut().map(|ed| match action {
            Some(0) => ed.add_frame(),
            Some(1) => ed.remove_frame(),
            Some(_) => ed.commit("durée de frame"),
            None => Ok(None),
        });
        if let Some(r) = r {
            self.pixel_apply(r);
        }
    }
}
