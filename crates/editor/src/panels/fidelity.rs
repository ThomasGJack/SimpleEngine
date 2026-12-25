//! Phase 192 : panneau « Fidélité ». Un bouton, puis un mot par sujet (fidèle, proche, à
//! revoir), une phrase et une image ou une courbe. Aucun réglage. L'IA voit le même tableau
//! (`fidelity_board`).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use egui::{
    Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, TextureHandle, Ui,
    Vec2,
};
use se_fidelity::{Checked, Curve, Desk, Mode, Options, Picture, Row, SubjectReport, Verdict};

use super::Viewer;
use crate::theme::{self, color};

/// Taille du dessin d'un sujet.
const DRAWING: Vec2 = Vec2::new(300.0, 130.0);
/// Lignes montrées en barres au plus, les plus fausses d'abord.
const BARS: usize = 8;

/// État du panneau : images déjà envoyées à la carte graphique.
#[derive(Default)]
pub struct FidelityPanel {
    shown: Option<Arc<Checked>>,
    textures: HashMap<String, TextureHandle>,
}

fn verdict_color(verdict: Verdict) -> Color32 {
    match verdict {
        Verdict::Faithful => color::ok(),
        Verdict::Close => color::warn(),
        Verdict::Review => color::error(),
        Verdict::Unknown => color::muted(),
    }
}

/// Ligne à montrer pour un sujet : la plus fausse de celles qui ont une image ou une courbe.
fn telling(subject: &SubjectReport) -> Option<&Row> {
    subject
        .rows
        .iter()
        .filter(|r| r.curve.is_some() || !r.pictures.is_empty())
        .max_by(|a, b| {
            let rank = |r: &Row| (r.status.red(), r.used.unwrap_or(0.0));
            let (a, b) = (rank(a), rank(b));
            a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
        })
}

/// Place du dessin : rétréci dans un panneau étroit.
fn drawing(ui: &Ui) -> Vec2 {
    Vec2::new(DRAWING.x.min(ui.available_width()), DRAWING.y)
}

fn draw_curve(ui: &mut Ui, curve: &Curve) {
    let (rect, _) = ui.allocate_exact_size(drawing(ui), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(6), color::viewport());
    let all = || curve.measured.iter().chain(&curve.expected);
    let range = |k: usize| {
        let (low, high) = all().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), p| {
            (l.min(p[k]), h.max(p[k]))
        });
        (low, (high - low).max(1e-12))
    };
    let (x, y) = (range(0), range(1));
    let inner = rect.shrink2(Vec2::new(10.0, 18.0));
    #[allow(clippy::cast_possible_truncation)]
    let place = |p: &[f64; 2]| {
        Pos2::new(
            inner.left() + ((p[0] - x.0) / x.1) as f32 * inner.width(),
            inner.bottom() - ((p[1] - y.0) / y.1) as f32 * inner.height(),
        )
    };
    for (points, stroke) in [
        (&curve.expected, Stroke::new(2.0, color::muted())),
        (&curve.measured, Stroke::new(2.0, color::accent())),
    ] {
        let line: Vec<Pos2> = points.iter().map(place).collect();
        for p in &line {
            painter.circle_filled(*p, 1.5, stroke.color);
        }
        painter.add(egui::Shape::line(line, stroke));
    }
    let small = FontId::proportional(10.0);
    painter.text(
        rect.left_top() + Vec2::new(6.0, 3.0),
        Align2::LEFT_TOP,
        &curve.y,
        small.clone(),
        color::muted(),
    );
    painter.text(
        rect.right_bottom() - Vec2::new(6.0, 3.0),
        Align2::RIGHT_BOTTOM,
        &curve.x,
        small,
        color::muted(),
    );
    ui.label(
        RichText::new("Orange : moteur. Gris : référence.")
            .small()
            .color(color::muted()),
    );
}

/// Sans image ni courbe : l'écart de chaque ligne, avec la limite permise.
fn draw_bars(ui: &mut Ui, subject: &SubjectReport) {
    let mut rows: Vec<&Row> = subject.rows.iter().filter(|r| r.used.is_some()).collect();
    rows.sort_by(|a, b| b.used.unwrap_or(0.0).total_cmp(&a.used.unwrap_or(0.0)));
    rows.truncate(BARS);
    let (rect, _) = ui.allocate_exact_size(drawing(ui), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(6), color::viewport());
    let inner = rect.shrink2(Vec2::new(10.0, 16.0));
    // La limite est aux deux tiers : un écart un peu trop grand se voit dépasser.
    let limit = inner.left() + inner.width() * 2.0 / 3.0;
    #[allow(clippy::cast_precision_loss)]
    let step = inner.height() / rows.len().max(4) as f32;
    for (i, row) in rows.iter().enumerate() {
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
        let (width, top) = (
            (row.used.unwrap_or(0.0).min(1.5) as f32 * inner.width() * 2.0 / 3.0).max(2.0),
            inner.top() + i as f32 * step,
        );
        let bar = Rect::from_min_size(Pos2::new(inner.left(), top), Vec2::new(width, step - 3.0));
        let tint = if row.status.red() {
            color::error()
        } else {
            color::ok()
        };
        painter.rect_filled(bar, CornerRadius::same(2), tint);
    }
    painter.line_segment(
        [
            Pos2::new(limit, inner.top() - 4.0),
            Pos2::new(limit, inner.bottom() + 4.0),
        ],
        Stroke::new(1.0, color::text()),
    );
    painter.text(
        Pos2::new(limit, rect.bottom() - 2.0),
        Align2::CENTER_BOTTOM,
        "écart permis",
        FontId::proportional(10.0),
        color::muted(),
    );
}

impl FidelityPanel {
    fn texture(&mut self, ui: &Ui, key: String, picture: &Picture) -> Option<TextureHandle> {
        if let Some(t) = self.textures.get(&key) {
            return Some(t.clone());
        }
        let image = se_render::ImageData::from_png_bytes(&picture.png, &picture.title).ok()?;
        let pixels = egui::ColorImage::from_rgba_unmultiplied(
            [image.width() as usize, image.height() as usize],
            image.rgba(),
        );
        let texture = ui
            .ctx()
            .load_texture(key.clone(), pixels, egui::TextureOptions::LINEAR);
        self.textures.insert(key, texture.clone());
        Some(texture)
    }

    fn draw_pictures(&mut self, ui: &mut Ui, row: &Row) {
        let half = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
        let width = half.min(DRAWING.x * 0.75);
        ui.horizontal(|ui| {
            for (i, picture) in row.pictures.iter().take(2).enumerate() {
                let Some(texture) = self.texture(ui, format!("{}#{i}", row.id), picture) else {
                    continue;
                };
                ui.vertical(|ui| {
                    let size = texture.resolution_vec2();
                    ui.image((texture.id(), Vec2::new(width, width * size.y / size.x)));
                    ui.label(RichText::new(&picture.title).small().color(color::muted()));
                });
            }
        });
    }

    fn subject(&mut self, ui: &mut Ui, subject: &SubjectReport) {
        theme::panel_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&subject.title).strong());
                theme::pill(ui, subject.verdict.text(), verdict_color(subject.verdict));
            });
            ui.label(&subject.sentence);
            if subject.verdict == Verdict::Unknown {
                return;
            }
            match telling(subject) {
                Some(row) => {
                    ui.label(RichText::new(&row.title).small().color(color::muted()));
                    match &row.curve {
                        Some(curve) => draw_curve(ui, curve),
                        None => self.draw_pictures(ui, row),
                    }
                }
                None => draw_bars(ui, subject),
            }
            for row in subject.rows.iter().filter(|r| r.status.red()) {
                ui.label(
                    RichText::new(format!("{} : {}.", row.title, row.complaint()))
                        .color(color::error()),
                );
                ui.label(
                    RichText::new(format!("Cause probable : {}", row.cause()))
                        .small()
                        .color(color::muted()),
                );
            }
        });
        ui.add_space(6.0);
    }
}

impl Viewer<'_> {
    pub(super) fn fidelity_ui(&mut self, ui: &mut Ui) {
        let desk = self
            .state
            .engine
            .world
            .get_resource_or_init::<Desk>()
            .clone();
        let progress = desk.progress();
        ui.horizontal(|ui| {
            let free = progress.running.is_none();
            let mode = ui
                .add_enabled_ui(free, |ui| {
                    if theme::accent_button(ui, "Vérifier le moteur").clicked() {
                        return Some(Mode::Short);
                    }
                    ui.button("Tout vérifier")
                        .on_hover_text("Essais longs et toutes les qualités : plusieurs minutes")
                        .clicked()
                        .then_some(Mode::Full)
                })
                .inner;
            if let Some(mode) = mode {
                let project = self
                    .state
                    .assets_root
                    .parent()
                    .unwrap_or(std::path::Path::new("."))
                    .to_path_buf();
                let options = Options {
                    mode,
                    ..Options::default()
                };
                if let Err(e) = desk.start(project, options) {
                    self.state.say(crate::state::Severity::Error, e);
                }
            }
            if let Some((step, seconds)) = &progress.running {
                ui.spinner();
                ui.label(format!("{step}, {seconds:.0} s"));
                ui.ctx().request_repaint_after(Duration::from_millis(250));
            }
        });
        let records = self
            .state
            .assets_root
            .join(se_audio::real::REFERENCE_FOLDER);
        self.ui_state.blind.show(ui, &records);
        if let Some(error) = &progress.error {
            ui.label(RichText::new(error).color(color::error()));
        }
        let Some(checked) = progress.last else {
            ui.label(
                RichText::new(
                    "Compare le moteur à la réalité : physique, voiture, sons, lumière… Le jeu \
                     ouvert n'est pas touché.",
                )
                .color(color::muted()),
            );
            return;
        };
        let panel = &mut self.ui_state.fidelity;
        if panel
            .shown
            .as_ref()
            .is_none_or(|s| !Arc::ptr_eq(s, &checked))
        {
            panel.textures.clear();
            panel.shown = Some(checked.clone());
        }
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for subject in &checked.report.subjects {
                    panel.subject(ui, subject);
                }
            });
    }
}
