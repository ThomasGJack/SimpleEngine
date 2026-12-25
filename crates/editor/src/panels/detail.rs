//! « Budget de temps » (phase 184), en tête du profileur : ce que coûte chaque simulation à détail
//! variable, ce qui est allégé, et les limites. Mêmes commandes annulables que l'outil MCP
//! `detail_settings`.

use egui::{RichText, Ui};
use se_detail::{
    Detail, DetailRequest, DetailView, Pool, SystemReport, describe, settings_command,
};

use super::Viewer;
use crate::state::Severity;
use crate::theme::{self, color};

impl Viewer<'_> {
    pub(super) fn detail_ui(&mut self, ui: &mut Ui) {
        let world = &self.state.engine.world;
        let Some(detail) = world.get_resource::<Detail>() else {
            return;
        };
        let (report, settings) = (detail.report(), detail.settings().clone());
        let mut shown = DetailView::is_on(world);
        let missed: Vec<String> = describe(world)["missed"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        let mut request = None;
        theme::section(ui, "Budget de temps");
        ui.horizontal_wrapped(|ui| {
            let mut everything = settings.everything;
            if ui
                .checkbox(&mut everything, "Tout calculer")
                .on_hover_text("Chaque simulation au plus fin, sans limite : pour comparer")
                .changed()
            {
                request = Some(DetailRequest {
                    everything: Some(everything),
                    ..DetailRequest::default()
                });
            }
            if ui
                .checkbox(&mut shown, "Montrer les zones dans la vue")
                .on_hover_text("Bleu : grossier. Vert : au plus fin. Rouge : allégé faute de temps")
                .changed()
            {
                self.state.engine.world.insert_resource(DetailView(shown));
            }
            let limits = [
                ("Image", "l'écran", settings.frame_ms),
                ("Règles du jeu", "sans limite", settings.game_ms),
            ];
            for (k, (label, free, known)) in limits.into_iter().enumerate() {
                ui.label(label);
                if let Some(ms) = limit(ui, known.unwrap_or(0.0), free) {
                    let (frame_ms, game_ms) = if k == 0 {
                        (Some(ms), None)
                    } else {
                        (None, Some(ms))
                    };
                    request = Some(DetailRequest {
                        frame_ms,
                        game_ms,
                        ..DetailRequest::default()
                    });
                }
            }
        });
        if report.systems.iter().all(|s| s.zones == 0) {
            let text = "Aucune simulation à détail variable pour l'instant : lancez la partie.";
            ui.label(RichText::new(text).color(color::muted()));
        } else {
            // Le tableau défile seul : un panneau étroit garde ses messages lisibles.
            let table = egui::ScrollArea::horizontal().id_salt("detail-table");
            table.show(ui, |ui| {
                egui::Grid::new("detail-systems")
                    .striped(true)
                    .num_columns(6)
                    .show(ui, |ui| {
                        for h in ["Simulation", "Zones", "Coût", "Complet", "Erreur", "Limite"] {
                            ui.label(RichText::new(h).strong());
                        }
                        ui.end_row();
                        for s in &report.systems {
                            let known = settings.limits.iter().find(|l| l.of == s.name);
                            if let Some(ms) = row(ui, s, known.map_or(0.0, |l| l.ms)) {
                                request = Some(DetailRequest {
                                    system: Some(s.name.to_owned()),
                                    ms: Some(ms),
                                    ..DetailRequest::default()
                                });
                            }
                            ui.end_row();
                        }
                    });
            });
            let eased = report.systems.iter().filter_map(|s| s.eased.as_ref());
            for text in eased.chain(&missed) {
                ui.add(egui::Label::new(RichText::new(text).color(color::warn())).wrap());
            }
        }
        ui.separator();
        if let Some(request) = request {
            match settings_command(&mut self.state.engine.world, request) {
                Ok(plan) => {
                    self.state.execute(plan.command);
                }
                Err(e) => self.state.say(Severity::Error, e),
            }
        }
    }
}

/// Champ d'une limite en ms, `0` pour aucune ; rend la valeur quand elle change.
fn limit(ui: &mut Ui, mut ms: f32, free: &'static str) -> Option<f32> {
    let drag = egui::DragValue::new(&mut ms)
        .range(0.0..=1000.0)
        .speed(0.05)
        .custom_formatter(move |v, _| {
            if v == 0.0 {
                free.to_owned()
            } else {
                format!("{v:.1} ms")
            }
        });
    ui.add(drag).changed().then_some(ms)
}

fn row(ui: &mut Ui, s: &SystemReport, known: f32) -> Option<f32> {
    ui.label(s.label).on_hover_text(s.pool.label());
    let levels: Vec<_> = s.by_level.iter().map(ToString::to_string).collect();
    ui.label(s.zones.to_string()).on_hover_text(format!(
        "Du plus grossier au plus fin : {}",
        levels.join(", ")
    ));
    // Les règles du jeu comptent en temps de référence : la mesure de cette machine ne décide rien.
    let cost = if s.pool == Pool::Game {
        s.planned_ms
    } else {
        s.measured_ms
    };
    ui.label(format!("{cost:.2} ms"));
    ui.label(format!("{:.2} ms", s.full_ms));
    let unit = if s.pool == Pool::Game { "seuil" } else { "px" };
    ui.label(format!("{:.2} {unit}", s.worst_error));
    limit(ui, known, "aucune")
}
