//! Phase 123 : feu, fumée et explosions simulés, en haut du panneau « Particules ».
//!
//! Un préréglage crée l'effet ; quelques curseurs le règlent, le reste se déduit. Même analyse
//! de texte et mêmes commandes annulables que l'outil MCP `fire_create`.

use egui::{RichText, Ui};
use se_command::{Command, EntityId};
use se_ecs::{SmokeFire, fire_from_text};
use serde_json::json;

use crate::theme::color;

use super::Viewer;

/// Préréglages (texte passé à `fire_from_text`).
const PRESETS: &[&str] = &[
    "torche",
    "feu de camp",
    "incendie",
    "fumée",
    "fumigène rouge",
    "vapeur",
    "explosion avec étincelles",
];

/// État de la section.
#[derive(Default)]
pub struct SmokeFireSection {
    /// Copie en cours d'édition ; validée au relâchement de la souris.
    pending: Option<(EntityId, SmokeFire)>,
    message: String,
}

/// Curseurs de `f` ; `true` si une valeur a changé.
fn controls(ui: &mut Ui, f: &mut SmokeFire) -> bool {
    let mut changed = ui.checkbox(&mut f.enabled, "Allumé").changed();
    let mut slide = |ui: &mut Ui, v: &mut f32, max: f32, log: bool, label: &str| {
        changed |= ui
            .add(egui::Slider::new(v, 0.0..=max).logarithmic(log).text(label))
            .changed();
    };
    if f.power > 0.0 {
        slide(ui, &mut f.power, 10_000.0, true, "puissance (kW)");
        slide(ui, &mut f.soot, 0.2, false, "suie");
    }
    if f.burst > 0.0 {
        slide(ui, &mut f.burst, 50.0, true, "combustible (kg)");
        slide(ui, &mut f.soot, 0.2, false, "suie");
    }
    if f.smoke > 0.0 {
        slide(ui, &mut f.smoke, 100.0, true, "fumée (g/s)");
    }
    slide(ui, &mut f.turbulence, 1.0, false, "tourbillons");
    slide(ui, &mut f.duration, 60.0, false, "durée (s, 0 = sans fin)");
    slide(
        ui,
        &mut f.repeat,
        60.0,
        false,
        "recommence toutes les (s, 0 = non)",
    );
    ui.horizontal(|ui| {
        ui.label("couleur de la fumée");
        changed |= ui.color_edit_button_rgb(&mut f.smoke_color).changed();
    });
    changed |= ui
        .checkbox(&mut f.light, "Les flammes éclairent la scène")
        .changed();
    changed |= ui.checkbox(&mut f.on_ground, "Posé au sol").changed();
    changed
}

impl Viewer<'_> {
    fn create_fire(&mut self, text: &str) {
        let effect = fire_from_text(text).value;
        let mut components = vec![
            ("Name".to_owned(), json!(text)),
            (
                "Transform3d".to_owned(),
                json!({ "translation": [0, 0, 0] }),
            ),
        ];
        if let Some(Ok(v)) = effect.fire.map(serde_json::to_value) {
            components.push(("SmokeFire".to_owned(), v));
        }
        if let Some(Ok(v)) = effect.sparks.map(serde_json::to_value) {
            components.push(("ParticleEmitter".to_owned(), v));
        }
        if let Some(out) = self.state.execute(Command::CreateEntity {
            id: None,
            components: components.into_iter().collect(),
            scene_order: None,
        }) {
            self.state.selected = out.entity;
        }
    }

    fn set_fire(&mut self, id: EntityId, fire: &SmokeFire) {
        match (fire.validate(), serde_json::to_value(fire)) {
            (Ok(()), Ok(value)) => {
                self.ui_state.particles.fire.message.clear();
                self.state.execute(Command::SetComponent {
                    id,
                    name: "SmokeFire".into(),
                    value,
                });
            }
            (Err(e), _) => self.ui_state.particles.fire.message = e,
            (_, Err(e)) => self.ui_state.particles.fire.message = e.to_string(),
        }
    }

    pub(super) fn smoke_fire_ui(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("Feu, fumée et explosions simulés").strong());
        let mut chosen = None;
        ui.horizontal_wrapped(|ui| {
            for preset in PRESETS {
                if ui.button(*preset).clicked() {
                    chosen = Some(*preset);
                }
            }
        });
        if let Some(text) = chosen {
            self.ui_state.particles.fire.pending = None;
            self.create_fire(text);
        }
        if !self.ui_state.particles.fire.message.is_empty() {
            ui.label(RichText::new(&self.ui_state.particles.fire.message).color(color::warn()));
        }
        let current = self.state.selected.and_then(|id| {
            let e = self.state.entity(id)?;
            let fire = self.state.engine.world.get::<SmokeFire>(e)?;
            Some((id, *fire))
        });
        if let Some((id, live)) = current {
            let pending = self.ui_state.particles.fire.pending;
            let waiting = pending.filter(|(p, _)| *p == id).map(|(_, f)| f);
            let mut fire = waiting.unwrap_or(live);
            let changed = controls(ui, &mut fire);
            if changed || waiting.is_some() {
                if ui.input(|i| i.pointer.any_down()) {
                    self.ui_state.particles.fire.pending = Some((id, fire));
                } else {
                    self.ui_state.particles.fire.pending = None;
                    if fire != live {
                        self.set_fire(id, &fire);
                    }
                }
            }
        }
        ui.separator();
        ui.label(RichText::new("Particules").strong());
    }
}
