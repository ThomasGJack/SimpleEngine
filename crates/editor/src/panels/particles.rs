//! Panneau « Particules » (phase 23) : règle le `ParticleEmitter` de l'entité sélectionnée.
//!
//! Préréglages en un clic ou description libre (même analyse que l'outil MCP
//! `effect_from_text`), puis curseurs. Chaque modification passe par
//! `Command::SetComponent` (annulable, visible au journal) ; pendant qu'un curseur est
//! tiré, la valeur n'est validée qu'au relâchement, pour ne pas remplir l'historique.

use egui::{RichText, Ui};
use se_command::{Command, EntityId};
use se_ecs::{EmitterShape, ParticleBlend, ParticleEmitter, effect_from_text};
use serde_json::json;

use crate::theme::color;

use super::Viewer;

/// Préréglages proposés (texte passé à l'analyse `effect_from_text`).
const PRESETS: &[&str] = &[
    "feu",
    "feu magique bleu",
    "fumée",
    "étincelles",
    "explosion",
    "fontaine",
    "poussière",
    "neige",
];

/// État du panneau.
#[derive(Default)]
pub struct ParticlesPanel {
    /// Description libre en cours de saisie.
    text: String,
    /// Copie en cours d'édition (entité, valeur) ; validée au relâchement de la souris.
    pending: Option<(EntityId, ParticleEmitter)>,
    /// Feu, fumée et explosions simulés (phase 123).
    pub(super) fire: super::smoke_fire::SmokeFireSection,
    /// Dernier message (mots ignorés, erreur).
    message: String,
}

fn rgba(ui: &mut Ui, label: &str, c: &mut [f32; 4]) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.color_edit_button_rgba_unmultiplied(c).changed()
    })
    .inner
}

fn range(ui: &mut Ui, label: &str, v: &mut [f32; 2], max: f32) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        let a = ui
            .add(egui::DragValue::new(&mut v[0]).range(0.0..=max).speed(0.02))
            .changed();
        let b = ui
            .add(egui::DragValue::new(&mut v[1]).range(0.0..=max).speed(0.02))
            .changed();
        a | b
    })
    .inner
}

/// Curseurs de l'émetteur ; `true` si une valeur a changé.
fn emitter_controls(ui: &mut Ui, p: &mut ParticleEmitter) -> bool {
    let mut changed = ui.checkbox(&mut p.enabled, "Actif").changed();
    changed |= ui
        .add(egui::Slider::new(&mut p.rate, 0.0..=5000.0).text("débit (/s)"))
        .changed();
    let mut max = p.max_particles as f32;
    if ui
        .add(
            egui::Slider::new(&mut max, 16.0..=ParticleEmitter::MAX_PARTICLES as f32)
                .logarithmic(true)
                .text("particules max"),
        )
        .changed()
    {
        p.max_particles = max as u32;
        changed = true;
    }
    changed |= range(ui, "durée de vie (s)", &mut p.lifetime, 30.0);
    changed |= range(ui, "vitesse (m/s)", &mut p.speed, 100.0);
    changed |= range(ui, "taille début / fin (m)", &mut p.size, 20.0);
    changed |= ui
        .add(egui::Slider::new(&mut p.spread, 0.0..=180.0).text("dispersion (°)"))
        .changed();
    changed |= ui
        .add(egui::Slider::new(&mut p.gravity[1], -20.0..=20.0).text("gravité Y"))
        .changed();
    changed |= ui
        .add(egui::Slider::new(&mut p.turbulence, 0.0..=5.0).text("turbulence"))
        .changed();
    changed |= ui
        .add(egui::Slider::new(&mut p.drag, 0.0..=5.0).text("freinage"))
        .changed();
    changed |= ui
        .add(egui::Slider::new(&mut p.radius, 0.0..=20.0).text("rayon de la source (m)"))
        .changed();
    changed |= ui
        .add(egui::Slider::new(&mut p.intensity, 0.0..=10.0).text("intensité"))
        .changed();
    changed |= ui
        .checkbox(&mut p.collide, "Rebondit sur le sol et les objets")
        .changed();
    if p.collide {
        changed |= ui
            .add(egui::Slider::new(&mut p.bounce, 0.0..=1.0).text("rebond"))
            .changed();
    }
    changed |= ui.checkbox(&mut p.lit, "Éclairé par la scène").changed();
    changed |= rgba(ui, "couleur début", &mut p.color_start);
    changed |= rgba(ui, "couleur fin", &mut p.color_end);
    ui.horizontal(|ui| {
        ui.label("forme");
        for shape in EmitterShape::ALL {
            changed |= ui
                .selectable_value(&mut p.shape, *shape, shape.name())
                .changed();
        }
    });
    ui.horizontal(|ui| {
        ui.label("mélange");
        for blend in ParticleBlend::ALL {
            changed |= ui
                .selectable_value(&mut p.blend, *blend, blend.name())
                .changed();
        }
    });
    changed
}

impl Viewer<'_> {
    fn set_emitter(&mut self, id: EntityId, p: &ParticleEmitter) {
        match (p.validate(), serde_json::to_value(p)) {
            (Ok(()), Ok(value)) => {
                self.state.execute(Command::SetComponent {
                    id,
                    name: "ParticleEmitter".into(),
                    value,
                });
            }
            (Err(e), _) => self.ui_state.particles.message = e,
            (_, Err(e)) => self.ui_state.particles.message = e.to_string(),
        }
    }

    fn apply_text(&mut self, id: Option<EntityId>, text: &str) {
        let parsed = effect_from_text(text);
        self.ui_state.particles.message = if parsed.ignored.is_empty() {
            String::new()
        } else {
            format!("mots ignorés : {}", parsed.ignored.join(", "))
        };
        if parsed.recognized.is_empty() {
            self.ui_state.particles.message = format!("aucun mot reconnu dans « {text} »");
            return;
        }
        match id {
            Some(id) => self.set_emitter(id, &parsed.value),
            None => {
                let Ok(value) = serde_json::to_value(&parsed.value) else {
                    return;
                };
                let components = [
                    ("Name".to_owned(), json!(text)),
                    (
                        "Transform3d".to_owned(),
                        json!({ "translation": [0, 0, 0] }),
                    ),
                    ("ParticleEmitter".to_owned(), value),
                ]
                .into_iter()
                .collect();
                if let Some(out) = self.state.execute(Command::CreateEntity {
                    id: None,
                    components,
                    scene_order: None,
                }) {
                    self.state.selected = out.entity;
                }
            }
        }
    }

    pub(super) fn particles_ui(&mut self, ui: &mut Ui) {
        self.smoke_fire_ui(ui);
        let selected = self.state.selected;
        let current = selected.and_then(|id| {
            let e = self.state.entity(id)?;
            self.state
                .engine
                .world
                .get::<ParticleEmitter>(e)
                .map(|p| (id, p.clone()))
        });
        let target = current.as_ref().map(|(id, _)| *id);
        ui.label(
            RichText::new(match target {
                Some(id) => format!("Émetteur de l'entité {id}"),
                None => {
                    "Aucun émetteur sélectionné : un préréglage crée une nouvelle entité.".into()
                }
            })
            .color(color::muted()),
        );
        let mut chosen = None;
        ui.horizontal_wrapped(|ui| {
            for preset in PRESETS {
                if ui.button(*preset).clicked() {
                    chosen = Some((*preset).to_owned());
                }
            }
        });
        ui.horizontal(|ui| {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.ui_state.particles.text)
                    .hint_text("décrire un effet : « grosse fumée verte »…"),
            );
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button("Appliquer").clicked() || enter {
                chosen = Some(self.ui_state.particles.text.clone());
            }
        });
        if let Some(text) = chosen {
            self.ui_state.particles.pending = None;
            self.apply_text(target, &text);
        }
        if !self.ui_state.particles.message.is_empty() {
            ui.label(RichText::new(&self.ui_state.particles.message).color(color::warn()));
        }
        let Some((id, live)) = current else {
            return;
        };
        ui.separator();
        let mut p = match &self.ui_state.particles.pending {
            Some((pid, p)) if *pid == id => p.clone(),
            _ => live.clone(),
        };
        let changed = emitter_controls(ui, &mut p);
        let dragging = ui.input(|i| i.pointer.any_down());
        if changed
            || self
                .ui_state
                .particles
                .pending
                .as_ref()
                .is_some_and(|(pid, _)| *pid == id)
        {
            if dragging {
                self.ui_state.particles.pending = Some((id, p));
            } else {
                self.ui_state.particles.pending = None;
                if p != live {
                    self.set_emitter(id, &p);
                }
            }
        }
    }
}
