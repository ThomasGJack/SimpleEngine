//! « Visage » (phase 200) : ce que dit et ressent un personnage, muscle par muscle au besoin. Mêmes
//! composants, et mêmes commandes annulables, que les outils MCP `lipsync_say` et `face_*`.

use egui::{Slider, TextEdit, Ui};
use se_character::face::{Activity, Muscle};
use se_character::{Character, Emotion, Expression, Feeling, Line, world_time};
use se_command::{Command, EntityId};
use se_ecs::entity::Entity;

use super::Viewer;
use crate::state::Severity;
use crate::theme;

const ACTIVITIES: [(Activity, &str); 4] = [
    (Activity::Auto, "Automatique"),
    (Activity::Rest, "Au repos"),
    (Activity::Reading, "Lit"),
    (Activity::Speaking, "Parle"),
];

/// Saisie en cours.
#[derive(Default)]
pub struct FaceSection {
    text: String,
    tone: String,
    /// Muscles en cours de réglage, validés au relâchement de la souris.
    pending: Option<(EntityId, Expression)>,
}

impl Viewer<'_> {
    pub(super) fn face_ui(&mut self, ui: &mut Ui, id: EntityId, entity: Entity) {
        let world = &self.state.engine.world;
        if world.get::<Character>(entity).is_none() {
            return;
        }
        let kept = world.get::<Expression>(entity).cloned().unwrap_or_default();
        let now = world_time(world);

        theme::section(ui, "Visage");
        let input = &mut self.ui_state.face;
        ui.add(TextEdit::singleline(&mut input.text).hint_text("Une réplique à dire"));
        ui.add(
            TextEdit::singleline(&mut input.tone)
                .hint_text("Jeu : d'après les mots, ou « avec colère puis regrette »"),
        );
        let ready = !input.text.trim().is_empty();
        if ui.add_enabled(ready, egui::Button::new("Dire")).clicked() {
            let (text, tone) = (input.text.clone(), input.tone.clone());
            let line = Line {
                tone: Some(tone.as_str()),
                ..Line::new(&text)
            };
            match line.perform(kept.clone(), now) {
                Ok((lip, face)) => self.set_components_of(
                    id,
                    "réplique",
                    &[
                        ("LipSync", serde_json::to_value(lip)),
                        ("Expression", serde_json::to_value(face)),
                    ],
                ),
                Err(e) => self.state.say(Severity::Error, e),
            }
        }

        let waiting = (self.ui_state.face.pending.take()).filter(|p| p.0 == id);
        let mut next = waiting.map_or_else(|| kept.clone(), |p| p.1);
        ui.horizontal_wrapped(|ui| {
            ui.label("Ressent");
            for emotion in Emotion::ALL {
                // Une émotion posée ici dure jusqu'au prochain clic.
                let on = (next.feelings.iter()).any(|f| f.emotion == emotion && f.hold.is_none());
                if ui.selectable_label(on, emotion.label()).clicked() {
                    if on {
                        next.feelings.retain(|f| f.emotion != emotion);
                    } else {
                        next.feel(Feeling::new(emotion, 1.0, now).lasting(), now);
                    }
                }
            }
        });
        for f in next.feelings.iter_mut().filter(|f| f.hold.is_none()) {
            ui.add(Slider::new(&mut f.strength, 0.0..=1.0).text(f.emotion.label()));
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Regard");
            for (activity, label) in ACTIVITIES {
                ui.selectable_value(&mut next.activity, activity, label);
            }
        });
        ui.collapsing("Muscles", |ui| {
            for name in Muscle::names() {
                let mut value = next.muscles.get(name).copied().unwrap_or(0.0);
                let label = name.replace('_', " ");
                if ui
                    .add(Slider::new(&mut value, 0.0..=1.0).text(label))
                    .changed()
                {
                    if value > 0.0 {
                        next.muscles.insert(name.to_owned(), value);
                    } else {
                        next.muscles.remove(name);
                    }
                }
            }
            if ui.button("Tout relâcher").clicked() {
                next.muscles.clear();
            }
        });
        if next != kept {
            if ui.input(|i| i.pointer.any_down()) {
                self.ui_state.face.pending = Some((id, next));
            } else {
                self.set_component_of(id, "Expression", &next);
            }
        }
    }

    /// Plusieurs composants d'un coup : une seule annulation.
    fn set_components_of(
        &mut self,
        id: EntityId,
        label: &str,
        values: &[(&str, serde_json::Result<serde_json::Value>)],
    ) {
        let mut commands = Vec::with_capacity(values.len());
        for (name, value) in values {
            match value {
                Ok(value) => commands.push(Command::SetComponent {
                    id,
                    name: (*name).to_owned(),
                    value: value.clone(),
                }),
                Err(e) => return self.state.say(Severity::Error, e.to_string()),
            }
        }
        self.state.execute(Command::Batch {
            label: label.to_owned(),
            commands,
        });
    }
}
