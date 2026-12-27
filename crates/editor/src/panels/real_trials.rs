//! Avion ou navire face aux essais réels (phase 208) : écarts et trajectoires superposées.
//! Le calcul se fait à part, l'éditeur reste fluide.

use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::{RichText, Sense, Stroke, Ui, Vec2};
use se_command::EntityId;
use se_vehicle::Built;
use se_vehicle::machine::reference::{Comparison, Overlay, Subject};

use crate::theme::{self, color};

type Outcome = Result<Comparison, String>;

/// État de la comparaison.
#[derive(Default)]
pub struct RealTrials {
    /// Véhicule comparé.
    of: Option<EntityId>,
    waiting: Option<Receiver<Outcome>>,
    result: Option<Outcome>,
}

impl RealTrials {
    /// Bouton, seulement pour un véhicule qui a des essais réels à sa mesure.
    pub fn button(&mut self, ui: &mut Ui, id: EntityId, built: &Built) {
        let subjects = Subject::of(built);
        if subjects.is_empty() && built.ship().is_none() {
            return;
        }
        let button = egui::Button::new("Face aux essais réels");
        let pressed = ui.add_enabled(self.waiting.is_none(), button).on_hover_text(
            "Rejoue les vols de la NASA, la soufflerie, la fiche technique ou les essais à la mer et superpose les trajectoires.",
        );
        if !pressed.clicked() {
            return;
        }
        let built = built.clone();
        let (send, receive) = channel();
        std::thread::spawn(move || {
            // Panneau refermé entre-temps : personne n'attend plus la réponse.
            let _ = send.send(compare(&subjects, &built));
        });
        self.of = Some(id);
        self.waiting = Some(receive);
        self.result = None;
    }

    /// Résultat du véhicule affiché.
    pub fn show(&mut self, ui: &mut Ui, id: EntityId) {
        if let Some(waiting) = &self.waiting {
            match waiting.try_recv() {
                Ok(outcome) => {
                    self.result = Some(outcome);
                    self.waiting = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.result = Some(Err("la comparaison s'est arrêtée, la relancer".into()));
                    self.waiting = None;
                }
                Err(TryRecvError::Empty) => ui.ctx().request_repaint(),
            }
        }
        if self.of != Some(id) {
            return;
        }
        theme::section(ui, "Essais réels");
        match &self.result {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Essais en cours…");
                });
            }
            Some(Err(e)) => {
                ui.label(RichText::new(e).color(color::error()));
            }
            Some(Ok(result)) => {
                for line in &result.lines {
                    let tint = if line.ok { color::ok() } else { color::warn() };
                    let text = format!(
                        "{} : {:.2} {} (référence {:.2}, écart permis {:.2})",
                        line.name, line.measured, line.unit, line.expected, line.allowed
                    );
                    ui.label(RichText::new(text).color(tint))
                        .on_hover_text(line.source);
                }
                for overlay in &result.overlays {
                    overlay_ui(ui, overlay);
                }
            }
        }
    }
}

fn compare(subjects: &[Subject], built: &Built) -> Outcome {
    let mut out = Comparison::default();
    for subject in subjects {
        subject.compare(&mut out)?;
    }
    if built.ship().is_some() {
        out.sea_trials(built, built.top_speed() / 0.514_444)?;
    }
    Ok(out)
}

/// Le moteur en trait, la référence en points.
fn overlay_ui(ui: &mut Ui, overlay: &Overlay) {
    ui.label(RichText::new(&overlay.name).strong());
    let side = ui.available_width().min(280.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, color::app_bg());
    let inner = rect.shrink(8.0);
    let bounds = overlay.bounds();
    let place = |p: &[f32; 2]| {
        let [x, y] = bounds.share(p);
        egui::pos2(
            inner.left() + x * inner.width(),
            inner.bottom() - y * inner.height(),
        )
    };
    let line = overlay.engine.iter().map(place).collect();
    painter.add(egui::Shape::line(line, Stroke::new(1.8, color::accent())));
    let every = (overlay.reference.len() / 30).max(1);
    for p in overlay.reference.iter().step_by(every) {
        painter.circle_filled(place(p), 2.5, color::ok());
    }
    let [x, y] = overlay.axes;
    let legend = if overlay.reference.is_empty() {
        format!("{y} selon {x}.")
    } else {
        format!("{y} selon {x}. Trait : moteur ; points : référence.")
    };
    ui.label(RichText::new(legend).small().color(color::muted()));
}
