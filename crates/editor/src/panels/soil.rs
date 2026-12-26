//! Sable, neige et boue (phase 188) : banc de sol, et ce que le sol rend à l'objet choisi.

use egui::{RichText, Ui};
use se_command::EntityId;
use se_ecs::entity::Entity;
use se_ecs::{SoilBench, SoilKind, SoilTrial};
use se_grains::bench::{Asked, BenchRequest, SoilTest, ask, bench_command};
use se_grains::{FeltBy, GroundFelt};

use super::Viewer;
use crate::state::Severity;
use crate::theme::{self, color};

const TRIALS: [(&str, SoilTrial); 4] = [
    ("Cylindre", SoilTrial::Cylinder),
    ("Pas", SoilTrial::Step),
    ("Roue", SoilTrial::Wheel),
    ("Pente", SoilTrial::Slope),
];

const SOILS: [(&str, SoilKind); 3] = [
    ("Sable", SoilKind::Sand),
    ("Neige", SoilKind::Snow),
    ("Boue", SoilKind::Mud),
];

fn soil_name(soil: SoilKind) -> &'static str {
    SOILS.iter().find(|s| s.1 == soil).map_or("Sol", |s| s.0)
}

impl Viewer<'_> {
    /// Entrée du menu « Autre » de la hiérarchie ; `true` si elle est choisie.
    pub(super) fn soil_create_ui(&mut self, ui: &mut Ui) -> bool {
        let mut wanted = None;
        ui.menu_button("Banc de sol", |ui| {
            for (label, trial) in TRIALS {
                if ui.button(label).clicked() {
                    wanted = Some(BenchRequest {
                        trial: Some(trial),
                        ..BenchRequest::default()
                    });
                }
            }
        });
        let Some(request) = wanted else {
            return false;
        };
        if let Some(id) = self.run_soil_bench(&request) {
            self.state.select(Some(id));
        }
        true
    }

    fn run_soil_bench(&mut self, request: &BenchRequest) -> Option<EntityId> {
        let plan = bench_command(&mut self.state.engine.world, request).map(|(plan, _)| plan);
        let id = plan.as_ref().ok().map(|p| p.id);
        match plan {
            Ok(plan) => {
                self.state.execute(plan.command);
            }
            Err(e) => self.state.say(Severity::Error, e),
        }
        id
    }

    /// Réglages et mesures d'un banc de sol ; force du sol sous n'importe quel objet.
    pub(super) fn soil_ui(&mut self, ui: &mut Ui, id: EntityId, entity: Entity) {
        let world = &self.state.engine.world;
        if let Some(felt) = (world.get_resource::<GroundFelt>()).and_then(|g| g.of(entity)) {
            theme::section(ui, "Sous lui");
            let soil = soil_name(felt.soil);
            ui.label(format!(
                "{soil} : {:.0} N, enfoncé de {:.1} cm",
                felt.force,
                felt.sink * 100.0
            ));
            let more = match felt.by {
                FeltBy::Feet => format!(
                    "{:.0} N quand le pied se pose, garde {:.0} % de son allure",
                    felt.peak,
                    felt.pace * 100.0
                ),
                FeltBy::Wheels => format!("Retenu par {:.0} N", felt.drag),
                FeltBy::Body => String::new(),
            };
            if !more.is_empty() {
                ui.label(RichText::new(more).color(color::muted()));
            }
        }
        let Some(bench) = world.get::<SoilBench>(entity).copied() else {
            return;
        };
        theme::section(ui, "Banc de sol");
        let mut request = None;
        ui.horizontal(|ui| {
            for (label, trial) in TRIALS {
                if ui.selectable_label(bench.trial == trial, label).clicked() {
                    request = Some(BenchRequest {
                        trial: Some(trial),
                        ..BenchRequest::default()
                    });
                }
            }
        });
        ui.horizontal(|ui| {
            for (label, soil) in SOILS {
                if ui.selectable_label(bench.soil == soil, label).clicked() {
                    request = Some(BenchRequest {
                        soil: Some(label.to_lowercase()),
                        ..BenchRequest::default()
                    });
                }
            }
        });
        match SoilTest::of(&bench).map(ask) {
            Err(problem) => {
                ui.label(RichText::new(problem).color(color::muted()));
            }
            Ok(Asked::Working(done)) => {
                ui.add(egui::ProgressBar::new(done).text("Calcul des grains"));
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(200));
            }
            Ok(Asked::Ready(recording)) => {
                egui::Grid::new(("banc de sol", id.0))
                    .num_columns(3)
                    .show(ui, |ui| {
                        for m in &recording.measures {
                            ui.label(m.name);
                            ui.label(format!("{:.1} {}", m.value, m.unit));
                            ui.label(match (m.expected, m.holds()) {
                                (Some(e), Some(true)) => {
                                    RichText::new(format!("attendu {e:.1}")).color(color::muted())
                                }
                                (Some(e), _) => RichText::new(format!("attendu {e:.1}, écart"))
                                    .color(color::warning()),
                                _ => RichText::new(""),
                            });
                            ui.end_row();
                        }
                    });
                if let Some(note) = recording.note {
                    ui.label(RichText::new(note).color(color::muted()));
                }
            }
        }
        if let Some(request) = request {
            self.run_soil_bench(&BenchRequest {
                id: Some(id),
                ..request
            });
        }
    }
}
