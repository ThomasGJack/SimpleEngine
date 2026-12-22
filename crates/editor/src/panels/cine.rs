//! Panneau « Cinématique » : timeline d'un `.secine` (pistes, clés, événements, tête de
//! lecture), aperçu à l'instant choisi, lecture, export vidéo, mode photo et replays.
//!
//! Le panneau appelle les mêmes outils que l'IA (`cine_preview`, `cine_export_video`,
//! `photo_save`, `replay_record`, `replay_play`…) via `EditorState::run_tool` : une seule
//! logique, journalisée et annulable. Les modifications faites par l'IA sont relues.

use std::time::{Instant, SystemTime};

use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2 as EVec2};
use se_cine::Cinematic;
use se_mcp::ToolContent;
use serde_json::json;

use super::Viewer;
use crate::state::Severity;
use crate::theme::{self, color};

/// État du panneau (dans `EditorUi`).
pub struct CinePanel {
    path: String,
    cine: Option<Cinematic>,
    loaded_mtime: Option<SystemTime>,
    time: f64,
    playing: bool,
    last_frame: Option<Instant>,
    preview: Option<egui::TextureHandle>,
    preview_time: Option<f64>,
    export_path: String,
    export_size: [u32; 2],
    photo_path: String,
    replay_path: String,
    replay_ticks: u32,
    replay_seconds: f64,
    files: Vec<String>,
    files_refreshed: Option<Instant>,
    last_result: Option<(bool, String)>,
}

impl Default for CinePanel {
    fn default() -> Self {
        Self {
            path: "cine/nouvelle.secine".to_owned(),
            cine: None,
            loaded_mtime: None,
            time: 0.0,
            playing: false,
            last_frame: None,
            preview: None,
            preview_time: None,
            export_path: "videos/cinematique.avi".to_owned(),
            export_size: [640, 360],
            photo_path: "photos/photo.png".to_owned(),
            replay_path: "replays/partie.sereplay".to_owned(),
            replay_ticks: 200,
            replay_seconds: 0.0,
            files: Vec::new(),
            files_refreshed: None,
            last_result: None,
        }
    }
}

fn png_texture(ctx: &egui::Context, png: &[u8]) -> Option<egui::TextureHandle> {
    let img = se_render::ImageData::from_png_bytes(png, "aperçu").ok()?;
    let image = egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.rgba(),
    );
    Some(ctx.load_texture("cine-preview", image, egui::TextureOptions::LINEAR))
}

fn list_secine(root: &std::path::Path, dir: &std::path::Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            list_secine(root, &path, out);
        } else if path
            .extension()
            .is_some_and(|e| e == se_cine::CINE_EXTENSION)
            && let Ok(rel) = path.strip_prefix(root)
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

fn first_png(content: &[ToolContent]) -> Option<&[u8]> {
    content.iter().find_map(|c| match c {
        ToolContent::Png(bytes) => Some(bytes.as_slice()),
        _ => None,
    })
}

fn summary(content: &[ToolContent]) -> String {
    content
        .iter()
        .rev()
        .find_map(|c| match c {
            ToolContent::Text(t) => Some(t.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

impl Viewer<'_> {
    pub(super) fn cine_ui(&mut self, ui: &mut Ui) {
        self.cine_reload_if_changed();
        let dt = self
            .ui_state
            .cine
            .last_frame
            .replace(Instant::now())
            .map_or(0.0, |t| t.elapsed().as_secs_f64());
        let panel = &mut self.ui_state.cine;
        if panel.playing
            && let Some(cine) = &panel.cine
        {
            panel.time += dt;
            if panel.time >= cine.duration {
                panel.time = cine.duration;
                panel.playing = false;
            }
            ui.ctx().request_repaint();
        }

        self.cine_file_bar(ui);
        let Some(cine) = self.ui_state.cine.cine.clone() else {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(
                        "Aucune cinématique ouverte. Choisissez un .secine ci-dessus ou créez-en un.\nL'IA peut tout faire par MCP : cine_create, cine_add_key, cine_preview, cine_export_video.",
                    )
                    .color(color::muted()),
                );
            });
            self.replay_bar(ui);
            return;
        };

        ui.horizontal(|ui| {
            let panel = &mut self.ui_state.cine;
            let label = if panel.playing { "Pause" } else { "Lire" };
            if ui.button(label).clicked() {
                if panel.time >= cine.duration {
                    panel.time = 0.0;
                }
                panel.playing = !panel.playing;
            }
            if ui
                .button("Début")
                .on_hover_text("Revenir au début")
                .clicked()
            {
                panel.time = 0.0;
            }
            ui.add(
                egui::Slider::new(&mut panel.time, 0.0..=cine.duration)
                    .suffix(" s")
                    .max_decimals(2),
            );
            ui.label(
                RichText::new(format!(
                    "{} · {:.1} s · {} i/s",
                    cine.name, cine.duration, cine.fps
                ))
                .color(color::muted()),
            );
        });
        self.timeline(ui, &cine);

        // Aperçu : rendu de l'image à l'instant courant (pendant la lecture : ~8 i/s).
        let panel = &self.ui_state.cine;
        let stale = panel
            .preview_time
            .is_none_or(|t| (t - panel.time).abs() > if panel.playing { 0.12 } else { 1e-6 });
        if stale {
            let t = panel.time;
            match self.state.run_tool_quiet(
                "cine_preview",
                json!({"path": panel.path, "t": t, "width": 480, "height": 270}),
            ) {
                Ok(content) => {
                    if let Some(png) = first_png(&content) {
                        self.ui_state.cine.preview = png_texture(ui.ctx(), png);
                    }
                }
                Err(e) => self.ui_state.cine.last_result = Some((false, e)),
            }
            self.ui_state.cine.preview_time = Some(t);
        }
        if let Some(tex) = &self.ui_state.cine.preview {
            let avail = ui.available_width().min(640.0);
            let size = tex.resolution_vec2() * (avail / tex.resolution_vec2().x);
            ui.image((tex.id(), size));
        }
        for event in cine.events_between(self.ui_state.cine.time - 1.5, self.ui_state.cine.time) {
            ui.label(
                RichText::new(format!("{:.1} s : {}", event.t, event.text)).color(color::accent()),
            );
        }

        ui.separator();
        theme::section(ui, "Export vidéo");
        ui.horizontal(|ui| {
            let panel = &mut self.ui_state.cine;
            ui.label("Fichier");
            ui.text_edit_singleline(&mut panel.export_path);
            ui.add(egui::DragValue::new(&mut panel.export_size[0]).range(16..=3840));
            ui.label("×");
            ui.add(egui::DragValue::new(&mut panel.export_size[1]).range(16..=2160));
            if theme::accent_button(ui, "Exporter").clicked() {
                let args = json!({
                    "path": panel.path, "output": panel.export_path,
                    "width": panel.export_size[0], "height": panel.export_size[1], "confirm": true
                });
                let result = self.state.run_tool("cine_export_video", args);
                self.cine_report(result);
            }
        });
        ui.horizontal(|ui| {
            let panel = &mut self.ui_state.cine;
            ui.label("Photo");
            ui.text_edit_singleline(&mut panel.photo_path);
            if ui.button("Enregistrer la photo").clicked() {
                let args = json!({"output": panel.photo_path, "confirm": true});
                let result = self.state.run_tool("photo_save", args);
                self.cine_report(result);
            }
        });
        self.replay_bar(ui);
        if let Some((ok, text)) = &self.ui_state.cine.last_result {
            let c = if *ok { color::ok() } else { color::error() };
            ui.label(RichText::new(text).color(c));
        }
    }

    fn cine_report(&mut self, result: Result<Vec<ToolContent>, String>) {
        let (ok, text) = match result {
            Ok(content) => (true, summary(&content)),
            Err(e) => (false, e),
        };
        self.state.say(
            if ok { Severity::Info } else { Severity::Error },
            format!("[cinématique] {text}"),
        );
        self.ui_state.cine.last_result = Some((ok, text));
    }

    fn replay_bar(&mut self, ui: &mut Ui) {
        ui.separator();
        theme::section(ui, "Replay");
        ui.horizontal(|ui| {
            let panel = &mut self.ui_state.cine;
            ui.text_edit_singleline(&mut panel.replay_path);
            ui.add(egui::DragValue::new(&mut panel.replay_ticks).range(1..=72000).suffix(" ticks"));
            if ui.button("Enregistrer le replay").on_hover_text("Simule et enregistre ce nombre de ticks").clicked() {
                let args = json!({"path": panel.replay_path, "ticks": panel.replay_ticks, "confirm": true});
                let result = self.state.run_tool("replay_record", args);
                self.cine_report(result);
            }
        });
        ui.horizontal(|ui| {
            let panel = &mut self.ui_state.cine;
            ui.add(
                egui::DragValue::new(&mut panel.replay_seconds)
                    .range(0.0..=3600.0)
                    .suffix(" s"),
            );
            if ui
                .button("Aller à cet instant")
                .on_hover_text("Annulable (Ctrl+Z)")
                .clicked()
            {
                let args = json!({"path": panel.replay_path, "seconds": panel.replay_seconds});
                let result = self.state.run_tool("replay_play", args);
                self.cine_report(result);
            }
        });
    }

    fn cine_file_bar(&mut self, ui: &mut Ui) {
        let refresh = self
            .ui_state
            .cine
            .files_refreshed
            .is_none_or(|t| t.elapsed().as_secs() >= 2);
        if refresh {
            self.ui_state.cine.files_refreshed = Some(Instant::now());
            let mut files = Vec::new();
            list_secine(&self.state.assets_root, &self.state.assets_root, &mut files);
            let panel = &mut self.ui_state.cine;
            // Rien d'ouvert : ouvrir la première cinématique du projet.
            if panel.cine.is_none()
                && !self.state.assets_root.join(&panel.path).exists()
                && let Some(first) = files.first()
            {
                panel.path.clone_from(first);
                panel.loaded_mtime = None;
            }
            panel.files = files;
        }
        ui.horizontal(|ui| {
            let panel = &mut self.ui_state.cine;
            egui::ComboBox::from_id_salt("cine-files")
                .selected_text(if panel.cine.is_some() {
                    panel.path.as_str()
                } else {
                    "Ouvrir…"
                })
                .show_ui(ui, |ui| {
                    for file in panel.files.clone() {
                        if ui.selectable_label(file == panel.path, &file).clicked() {
                            panel.path = file;
                            panel.loaded_mtime = None;
                            panel.cine = None;
                            panel.preview_time = None;
                        }
                    }
                });
            ui.text_edit_singleline(&mut panel.path);
            if ui.button("Nouvelle (30 s)").clicked() {
                let args = json!({"path": panel.path, "duration": 30.0});
                let result = self.state.run_tool("cine_create", args);
                self.ui_state.cine.loaded_mtime = None;
                self.ui_state.cine.files_refreshed = None;
                self.cine_report(result);
            }
        });
    }

    fn cine_reload_if_changed(&mut self) {
        let panel = &mut self.ui_state.cine;
        let path = self.state.assets_root.join(&panel.path);
        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if mtime.is_none() {
            panel.cine = None;
            return;
        }
        if mtime == panel.loaded_mtime {
            return;
        }
        panel.loaded_mtime = mtime;
        panel.preview_time = None;
        match std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|t| Cinematic::from_json(&t, &panel.path).map_err(|e| e.to_string()))
        {
            Ok(cine) => {
                panel.time = panel.time.min(cine.duration);
                panel.cine = Some(cine);
            }
            Err(e) => {
                panel.cine = None;
                panel.last_result = Some((false, e));
            }
        }
    }

    /// Pistes en lignes, clés en losanges, événements en haut, tête de lecture orange.
    fn timeline(&mut self, ui: &mut Ui, cine: &Cinematic) {
        let rows: Vec<(String, Vec<f64>)> = cine
            .tracks
            .iter()
            .map(|t| {
                let target = match &t.target {
                    se_cine::Target::Id(id) => id.to_string(),
                    se_cine::Target::Name(n) => n.clone(),
                };
                let label = if t.field.is_empty() {
                    format!("{target} · {}", t.component)
                } else {
                    format!("{target} · {}.{}", t.component, t.field)
                };
                (label, t.keys.iter().map(|k| k.t).collect())
            })
            .chain(
                cine.camera
                    .iter()
                    .map(|(f, keys)| (format!("caméra · {f}"), keys.iter().map(|k| k.t).collect())),
            )
            .collect();
        let row_h = 18.0;
        let label_w = 190.0;
        let height = row_h * (rows.len() as f32 + 1.0) + 6.0;
        let (rect, response) = ui.allocate_exact_size(
            EVec2::new(ui.available_width(), height),
            Sense::click_and_drag(),
        );
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, theme::CONTROL_RADIUS, color::viewport());
        let track_rect = Rect::from_min_max(Pos2::new(rect.left() + label_w, rect.top()), rect.max);
        let x_of = |t: f64| track_rect.left() + (t / cine.duration) as f32 * track_rect.width();
        // Graduations chaque seconde (chaque 5 s marquée).
        let mut s = 0.0;
        while s <= cine.duration {
            let major = (s as u32).is_multiple_of(5);
            painter.line_segment(
                [
                    Pos2::new(x_of(s), rect.top()),
                    Pos2::new(x_of(s), rect.top() + if major { 8.0 } else { 4.0 }),
                ],
                Stroke::new(1.0, color::border()),
            );
            s += 1.0;
        }
        for e in &cine.events {
            let p = Pos2::new(x_of(e.t), rect.top() + row_h * 0.5 + 3.0);
            painter.circle_filled(p, 3.5, color::warn());
        }
        painter.text(
            Pos2::new(rect.left() + 6.0, rect.top() + row_h * 0.5 + 3.0),
            egui::Align2::LEFT_CENTER,
            "événements",
            egui::FontId::proportional(11.0),
            color::muted(),
        );
        for (i, (label, keys)) in rows.iter().enumerate() {
            let y = rect.top() + row_h * (i as f32 + 1.5) + 3.0;
            painter.text(
                Pos2::new(rect.left() + 6.0, y),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(11.0),
                color::text(),
            );
            painter.line_segment(
                [
                    Pos2::new(track_rect.left(), y),
                    Pos2::new(track_rect.right(), y),
                ],
                Stroke::new(1.0, color::border()),
            );
            for t in keys {
                let c = Pos2::new(x_of(*t), y);
                let d = 4.5;
                painter.add(egui::Shape::convex_polygon(
                    vec![
                        Pos2::new(c.x, c.y - d),
                        Pos2::new(c.x + d, c.y),
                        Pos2::new(c.x, c.y + d),
                        Pos2::new(c.x - d, c.y),
                    ],
                    color::text(),
                    Stroke::NONE,
                ));
            }
        }
        let x = x_of(self.ui_state.cine.time);
        painter.line_segment(
            [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
            Stroke::new(2.0, color::accent()),
        );
        painter.rect_stroke(
            rect,
            theme::CONTROL_RADIUS,
            Stroke::new(1.0, Color32::from_gray(60)),
            egui::StrokeKind::Inside,
        );
        if (response.clicked() || response.dragged())
            && let Some(pos) = response.interact_pointer_pos()
            && pos.x >= track_rect.left()
        {
            let t = f64::from((pos.x - track_rect.left()) / track_rect.width()) * cine.duration;
            self.ui_state.cine.time = t.clamp(0.0, cine.duration);
            self.ui_state.cine.playing = false;
        }
    }
}
