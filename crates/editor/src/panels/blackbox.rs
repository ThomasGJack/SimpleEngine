//! Boîte noire dans le panneau « Profileur » (phase 228) : les dernières minutes du moteur et de
//! la machine en courbes, ce qui remplit la mémoire, et ce qui a ralenti le jeu. Mêmes données et
//! même diagnostic que l'outil MCP `performance_report`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use se_debug::BlackBox;
use se_debug::blackbox::{Diagnosis, Level, Metric, Recording, diagnose};

use super::Viewer;
use crate::theme::{self, color};

/// Passage montré en direct (s).
const SHOWN_SECONDS: f64 = 120.0;
/// Temps entre deux lectures : une mesure arrive toutes les demi-secondes.
const REFRESH: Duration = Duration::from_millis(500);
const CHART_HEIGHT: f32 = 64.0;

/// Ce que le panneau montre, relu de temps en temps.
#[derive(Clone)]
struct Shown {
    read: Instant,
    last_game: bool,
    rec: Arc<Recording>,
    diagnosis: Arc<Diagnosis>,
}

/// Une courbe : sa valeur, celle de tous les programmes s'il y en a une, et son haut d'échelle
/// s'il est fixe.
struct Chart {
    title: &'static str,
    metric: Metric,
    all: Option<Metric>,
    top: Option<f64>,
}

const CHARTS: [Chart; 4] = [
    Chart {
        title: "Images par seconde",
        metric: Metric::Fps,
        all: None,
        top: None,
    },
    Chart {
        title: "Processeur",
        metric: Metric::CpuProgramPct,
        all: Some(Metric::CpuTotalPct),
        top: Some(100.0),
    },
    Chart {
        title: "Mémoire vive",
        metric: Metric::RamProgramMb,
        all: Some(Metric::RamUsedMb),
        top: None,
    },
    Chart {
        title: "Carte graphique",
        metric: Metric::GpuPct,
        all: None,
        top: Some(100.0),
    },
];

/// « 812 Mo », « 6,2 Go », « 43 % », « 118 ».
fn shown(metric: Metric, v: f64) -> String {
    match metric.unit() {
        "Mo" if v >= 1024.0 => format!("{:.1} Go", v / 1024.0).replace('.', ","),
        "Mo" => format!("{v:.0} Mo"),
        "%" => format!("{v:.0} %"),
        "ms" => format!("{v:.1} ms").replace('.', ","),
        _ => format!("{v:.0}"),
    }
}

/// « 1:07 » depuis le début.
fn clock(t: f64) -> String {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let s = t.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Haut d'échelle rond au-dessus de `v`.
fn round_top(v: f64) -> f64 {
    let unit = 10f64.powf(v.max(1.0).log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|k| k * unit)
        .find(|top| *top >= v)
        .unwrap_or(v)
}

fn chart(ui: &mut Ui, rec: &Recording, chart: &Chart, width: f32) {
    ui.vertical(|ui| {
        ui.set_width(width);
        let last = |m| rec.moments.iter().rev().find_map(|x| x.values.get(m));
        let Some(now) = last(chart.metric) else {
            ui.label(RichText::new(chart.title).small().color(color::muted()));
            ui.label(
                RichText::new("non mesuré sur cette machine")
                    .small()
                    .color(color::muted()),
            );
            return;
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(chart.title).small().color(color::muted()));
            ui.label(RichText::new(shown(chart.metric, now)).strong());
            if let Some((all, v)) = chart.all.and_then(|m| Some((m, last(m)?))) {
                ui.label(
                    RichText::new(format!("sur {} en tout", shown(all, v)))
                        .small()
                        .color(color::muted()),
                );
            }
        });
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(width, CHART_HEIGHT), Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(6), color::viewport());
        let (from, to) = (
            rec.moments.first().map_or(0.0, |m| m.t),
            rec.seconds().max(1.0),
        );
        let highest = (rec.series(chart.metric))
            .chain(chart.all.into_iter().flat_map(|m| rec.series(m)))
            .map(|(_, v)| v)
            .fold(1.0, f64::max);
        let top = chart.top.unwrap_or_else(|| round_top(highest));
        #[allow(clippy::cast_possible_truncation)]
        let place = |(t, v): (f64, f64)| {
            let x = ((t - from) / (to - from).max(0.1)) as f32;
            let y = (v / top).min(1.0) as f32;
            Pos2::new(
                rect.left() + x * rect.width(),
                rect.bottom() - 2.0 - y * (rect.height() - 6.0),
            )
        };
        for e in &rec.events {
            let x = place((e.t, 0.0)).x;
            painter.vline(x, rect.y_range(), Stroke::new(1.0, color::border()));
        }
        let line = |metric: Metric, stroke: Stroke| {
            let points: Vec<Pos2> = rec.series(metric).map(place).collect();
            painter.add(egui::Shape::line(points, stroke));
        };
        if let Some(all) = chart.all {
            line(all, Stroke::new(1.5, color::muted()));
        }
        line(chart.metric, Stroke::new(2.0, color::accent()));
        painter.text(
            rect.left_top() + Vec2::new(4.0, 2.0),
            Align2::LEFT_TOP,
            shown(chart.metric, top),
            FontId::proportional(10.0),
            color::muted(),
        );
        let Some(pos) = response.hover_pos() else {
            return;
        };
        let nearest = rec.moments.iter().min_by(|a, b| {
            let gap = |t: f64| (place((t, 0.0)).x - pos.x).abs();
            gap(a.t).total_cmp(&gap(b.t))
        });
        let Some(m) = nearest else { return };
        painter.vline(
            place((m.t, 0.0)).x,
            rect.y_range(),
            Stroke::new(1.0, color::text()),
        );
        let mut text = format!("à {}", clock(m.t));
        for metric in [
            Metric::Fps,
            Metric::WorstMs,
            Metric::CpuProgramPct,
            Metric::CpuTotalPct,
            Metric::GpuPct,
            Metric::GpuMs,
            Metric::RamProgramMb,
            Metric::RamPct,
            Metric::VramMb,
        ] {
            if let Some(v) = m.values.get(metric) {
                text.push_str(&format!("\n{} : {}", metric.help(), shown(metric, v)));
            }
        }
        for e in rec.events.iter().filter(|e| (e.t - m.t).abs() < 1.0) {
            text.push_str(&format!("\n» {}", e.text));
        }
        response.on_hover_text(text);
    });
}

fn findings(ui: &mut Ui, diagnosis: &Diagnosis) {
    if diagnosis.findings.is_empty() {
        ui.label(
            RichText::new("Rien n'a ralenti les images sur ce passage.").color(color::muted()),
        );
    }
    for f in diagnosis.findings.iter().take(5) {
        let (word, tint): (_, Color32) = match f.level {
            Level::Problem => ("problème", color::error()),
            Level::Warning => ("à surveiller", color::warn()),
            Level::Info => ("à savoir", color::muted()),
        };
        ui.horizontal_wrapped(|ui| {
            let (dot, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
            ui.painter().circle_filled(dot.center(), 4.0, tint);
            ui.label(RichText::new(word).small().strong());
            ui.label(&f.text);
        });
    }
}

/// Barres de ce qui remplit la mémoire, du plus gros au plus petit.
fn holders(ui: &mut Ui, rec: &Recording) {
    let Some(content) = rec.memory.last().filter(|c| !c.ram.is_empty()) else {
        return;
    };
    ui.add_space(6.0);
    theme::section(ui, "Ce qui remplit la mémoire vive");
    let most = content.ram[0].mb.max(0.1);
    egui::Grid::new("blackbox-holders")
        .num_columns(3)
        .show(ui, |ui| {
            for h in content.ram.iter().take(6) {
                ui.label(RichText::new(&h.name).small());
                let (rect, response) =
                    ui.allocate_exact_size(Vec2::new(140.0, 10.0), Sense::hover());
                #[allow(clippy::cast_possible_truncation)]
                let width = (rect.width() * (h.mb / most) as f32).max(2.0);
                let bar = Rect::from_min_size(rect.min, Vec2::new(width, rect.height()));
                ui.painter()
                    .rect_filled(bar, CornerRadius::same(3), color::accent());
                if !h.largest.is_empty() {
                    let lines = (h.largest.iter())
                        .map(|(n, mb)| format!("{n} : {}", shown(Metric::RamProgramMb, *mb)));
                    response.on_hover_text(lines.collect::<Vec<_>>().join("\n"));
                }
                ui.label(RichText::new(shown(Metric::RamProgramMb, h.mb)).small());
                ui.end_row();
            }
        });
}

impl Viewer<'_> {
    pub(super) fn blackbox_ui(&mut self, ui: &mut Ui) {
        let Some(recorder) = self.state.engine.world.get_resource::<BlackBox>().cloned() else {
            return;
        };
        let id = ui.scope_id().with("boite-noire");
        let before = ui.data(|d| d.get_temp::<Shown>(id));
        let mut last_game = before.as_ref().is_some_and(|s| s.last_game);
        ui.set_max_width(ui.available_width().min(ui.clip_rect().width()));
        ui.horizontal_wrapped(|ui| {
            theme::section(ui, "Boîte noire");
            ui.selectable_value(&mut last_game, false, "En direct");
            ui.selectable_value(&mut last_game, true, "Dernière partie");
            ui.label(
                RichText::new("toujours allumée ; l'IA la lit avec performance_report")
                    .small()
                    .color(color::muted()),
            );
        });
        let fresh = before.filter(|s| s.last_game == last_game && s.read.elapsed() < REFRESH);
        let now = fresh.or_else(|| {
            let rec = if last_game {
                recorder.last_game()
            } else {
                recorder.recent(SHOWN_SECONDS).map(Arc::new)
            }
            .unwrap_or_default();
            Some(Shown {
                read: Instant::now(),
                last_game,
                diagnosis: Arc::new(diagnose(&rec)),
                rec,
            })
        });
        let Some(now) = now else { return };
        ui.data_mut(|d| d.insert_temp(id, now.clone()));
        let rec = &now.rec;
        if rec.moments.is_empty() {
            let text = if last_game {
                "Aucune partie jouée depuis l'ouverture de l'éditeur."
            } else {
                "Les premières mesures arrivent."
            };
            ui.label(RichText::new(text).color(color::muted()));
            ui.add_space(8.0);
            return;
        }
        let gap = ui.spacing().item_spacing.x;
        let columns = if ui.available_width() >= 560.0 { 2 } else { 1 };
        #[allow(clippy::cast_precision_loss)]
        let width = (ui.available_width() - gap * (columns - 1) as f32) / columns as f32;
        for pair in CHARTS.chunks(columns) {
            ui.horizontal_top(|ui| {
                for c in pair {
                    chart(ui, rec, c, width);
                }
            });
        }
        ui.add_space(4.0);
        findings(ui, &now.diagnosis);
        holders(ui, rec);
        ui.add_space(8.0);
        ui.separator();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_like_a_person_writes_them() {
        assert_eq!(shown(Metric::RamProgramMb, 812.4), "812 Mo");
        assert_eq!(shown(Metric::RamProgramMb, 6348.8), "6,2 Go");
        assert_eq!(shown(Metric::CpuTotalPct, 43.2), "43 %");
        assert_eq!(clock(67.9), "1:07");
        assert!((round_top(118.0) - 200.0).abs() < 1e-9);
    }
}
