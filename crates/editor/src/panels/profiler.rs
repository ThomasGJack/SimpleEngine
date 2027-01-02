//! Panneau « Profileur » (phase 63) : temps de chaque image (logique, rendu, interface,
//! GPU), statistiques par portée, export de trace Chrome.

use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};

use super::Viewer;
use crate::theme::color;

/// Couleur d'une portée de premier niveau dans le graphe.
fn scope_color(name: &str) -> Color32 {
    match name {
        "logique" => color::accent(),
        "rendu" => Color32::from_rgb(0x5a, 0xa9, 0xf0),
        "interface" => color::ok(),
        "mcp" => color::warn(),
        _ => Color32::from_rgb(0x9a, 0x8c, 0xf0),
    }
}

const GPU_COLOR: Color32 = Color32::from_rgb(0xe0, 0x6c, 0xd8);

impl Viewer<'_> {
    pub(super) fn profiler_ui(&mut self, ui: &mut Ui) {
        // Dans sa propre fenêtre, rien d'autre ne fait défiler le panneau.
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| self.profiler_parts(ui));
    }

    #[allow(clippy::too_many_lines)]
    fn profiler_parts(&mut self, ui: &mut Ui) {
        self.blackbox_ui(ui);
        self.detail_ui(ui);
        let profiler = self.state.profiler.clone();
        let recording = profiler.is_recording();
        ui.horizontal(|ui| {
            if recording {
                if ui.button("Arrêter la mesure").clicked() {
                    profiler.stop();
                }
                ui.label(RichText::new("enregistrement en cours").color(color::error()));
            } else if ui.button("Démarrer la mesure").clicked() {
                profiler.start();
            }
            let has_frames = profiler.frame_count() > 0;
            if ui
                .add_enabled(has_frames, egui::Button::new("Exporter la trace"))
                .on_hover_text("profiles/editeur.json, ouvrable dans ui.perfetto.dev")
                .clicked()
            {
                self.state.export_profile();
            }
            let prof = profiler.lock();
            let gpu = match (prof.gpu_supported(), prof.last_gpu_ms()) {
                (_, Some(ms)) => format!("GPU {ms:.2} ms"),
                (Some(false), None) => "GPU : horodatage indisponible".to_owned(),
                _ => "GPU : —".to_owned(),
            };
            ui.label(
                RichText::new(format!("{} images · {gpu}", prof.frame_count()))
                    .color(color::muted())
                    .small(),
            );
        });

        let prof = profiler.lock();
        let frames = prof.frames();
        let stats = prof.stats();
        drop(prof);

        // Graphe : une barre empilée par image (portées de premier niveau) + temps GPU.
        let height = 150.0;
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(6), color::viewport());
        let shown: Vec<_> = frames.iter().rev().take(300).rev().collect();
        let max_ms = shown
            .iter()
            .map(|f| (f.duration_us / 1000.0).max(f.gpu_ms.unwrap_or(0.0)))
            .fold(20.0_f64, f64::max)
            .min(200.0);
        #[allow(clippy::cast_possible_truncation)]
        let y_of = |ms: f64| rect.bottom() - (ms / max_ms) as f32 * (rect.height() - 14.0);
        for (budget, label) in [(16.67, "60 i/s"), (33.33, "30 i/s")] {
            if budget < max_ms {
                let y = y_of(budget);
                painter.line_segment(
                    [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                    Stroke::new(1.0, color::border()),
                );
                painter.text(
                    Pos2::new(rect.right() - 4.0, y - 2.0),
                    Align2::RIGHT_BOTTOM,
                    label,
                    FontId::proportional(10.0),
                    color::muted(),
                );
            }
        }
        if shown.is_empty() {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Cliquer « Démarrer la mesure » (ou outil MCP profile_start) pour mesurer chaque image",
                FontId::proportional(13.0),
                color::muted(),
            );
        } else {
            #[allow(clippy::cast_precision_loss)]
            let bar_w = (rect.width() / 300.0).max(1.0);
            let mut gpu_points = Vec::new();
            for (i, frame) in shown.iter().enumerate() {
                #[allow(clippy::cast_precision_loss)]
                let x = rect.left() + i as f32 * bar_w;
                let mut acc = 0.0;
                for scope in frame.scopes.iter().filter(|s| s.depth == 0) {
                    let ms = scope.duration_us / 1000.0;
                    let r = Rect::from_min_max(
                        Pos2::new(x, y_of(acc + ms)),
                        Pos2::new(x + bar_w - 0.5, y_of(acc)),
                    );
                    painter.rect_filled(r, CornerRadius::ZERO, scope_color(&scope.name));
                    acc += ms;
                }
                let total = frame.duration_us / 1000.0;
                if total > acc {
                    let r = Rect::from_min_max(
                        Pos2::new(x, y_of(total)),
                        Pos2::new(x + bar_w - 0.5, y_of(acc)),
                    );
                    painter.rect_filled(r, CornerRadius::ZERO, color::border());
                }
                if let Some(gpu) = frame.gpu_ms {
                    gpu_points.push(Pos2::new(x + bar_w / 2.0, y_of(gpu)));
                }
            }
            if gpu_points.len() > 1 {
                painter.add(egui::Shape::line(gpu_points, Stroke::new(1.5, GPU_COLOR)));
            }
            if let Some(pos) = response.hover_pos() {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let i = ((pos.x - rect.left()) / bar_w) as usize;
                if let Some(frame) = shown.get(i) {
                    let mut text = format!(
                        "image {} : {:.2} ms",
                        frame.index,
                        frame.duration_us / 1000.0
                    );
                    for s in &frame.scopes {
                        text.push_str(&format!(
                            "\n{}{} {:.2} ms",
                            "  ".repeat(s.depth as usize),
                            s.name,
                            s.duration_us / 1000.0
                        ));
                    }
                    if let Some(gpu) = frame.gpu_ms {
                        text.push_str(&format!("\nGPU {gpu:.2} ms"));
                    }
                    response.on_hover_text(text);
                }
            }
        }
        painter.text(
            Pos2::new(rect.left() + 6.0, rect.top() + 4.0),
            Align2::LEFT_TOP,
            format!("{max_ms:.0} ms"),
            FontId::proportional(10.0),
            color::muted(),
        );

        // Légende.
        ui.horizontal(|ui| {
            let swatch = |ui: &mut Ui, c: Color32, name: &str| {
                let (r, _) = ui.allocate_exact_size(Vec2::new(10.0, 10.0), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(2), c);
                ui.label(RichText::new(name).small());
            };
            for name in ["logique", "rendu", "interface", "mcp"] {
                swatch(ui, scope_color(name), name);
            }
            swatch(ui, GPU_COLOR, "GPU");
        });

        // Statistiques par portée.
        egui::Grid::new("profiler-stats")
            .striped(true)
            .num_columns(5)
            .show(ui, |ui| {
                for h in ["Portée", "Mesures", "Moyenne", "95 %", "Max"] {
                    ui.label(RichText::new(h).strong());
                }
                ui.end_row();
                for s in &stats {
                    ui.label(&s.name);
                    ui.label(s.count.to_string());
                    ui.label(format!("{:.3} ms", s.mean_ms));
                    ui.label(format!("{:.3} ms", s.p95_ms));
                    ui.label(format!("{:.3} ms", s.max_ms));
                    ui.end_row();
                }
            });
    }
}
