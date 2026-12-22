//! « Matière réelle » dans l'inspecteur (phase 152) : on cherche « chêne », on clique, et
//! poids, frottement, rebond, son et aspect suivent. Même commande annulable que l'outil MCP
//! `matter_apply` et que `material.apply` en Luau.

use egui::{RichText, Ui};
use se_command::{EntityId, MatterLibrary, MatterRequest, matter_command};
use se_ecs::RealMaterial;
use se_matter::Library;

use super::Viewer;
use crate::state::Severity;
use crate::theme::{self, color};

/// Nombre de résultats montrés.
const SHOWN: usize = 12;

/// Recherche en cours.
#[derive(Default)]
pub struct MatterPicker {
    text: String,
}

impl Viewer<'_> {
    pub(super) fn matter_ui(
        &mut self,
        ui: &mut Ui,
        id: EntityId,
        entity: bevy_ecs::entity::Entity,
    ) {
        let Ok(library) = MatterLibrary::of(&self.state.engine.world) else {
            return;
        };
        let current = self.state.engine.world.get::<RealMaterial>(entity).cloned();
        theme::section(ui, "Matière réelle");
        let mut wanted = None;
        if let Some(current) = &current {
            wanted = current_ui(ui, &library, current);
        }
        ui.add(
            egui::TextEdit::singleline(&mut self.ui_state.matter.text)
                .hint_text("acier, chêne, verre, granite…")
                .desired_width(f32::INFINITY),
        );
        if !self.ui_state.matter.text.trim().is_empty() {
            let found = library.search(&self.ui_state.matter.text, None);
            for material in found.iter().take(SHOWN) {
                if ui.button(&material.name_fr).clicked() {
                    wanted = Some(RealMaterial {
                        material: material.id.clone(),
                        finish: material.finish.clone(),
                        wet: false,
                    });
                }
            }
            if found.len() != found.len().min(SHOWN) || found.is_empty() {
                let text = format!("{} matériau(x) trouvé(s)", found.len());
                ui.label(RichText::new(text).small().color(color::muted()));
            }
        }
        if let Some(wanted) = wanted {
            self.apply_matter(&library, id, &wanted);
        }
    }

    fn apply_matter(&mut self, library: &Library, id: EntityId, wanted: &RealMaterial) {
        let request = MatterRequest {
            material: &wanted.material,
            finish: Some(&wanted.finish),
            wet: wanted.wet,
        };
        let engine = &mut self.state.engine;
        match matter_command(&mut engine.world, &engine.registry, library, id, request) {
            Ok((command, plan)) => {
                self.ui_state.matter.text.clear();
                self.state.execute(command);
                for assumption in plan.assumptions {
                    self.state.say(Severity::Info, assumption);
                }
            }
            Err(e) => self.state.say(Severity::Error, e.to_string()),
        }
    }
}

/// Matière actuelle : finition, surface mouillée et grandeurs utiles au jeu.
fn current_ui(ui: &mut Ui, library: &Library, current: &RealMaterial) -> Option<RealMaterial> {
    let Ok(material) = library.material(&current.material) else {
        let text = format!("« {} » n'est plus dans la bibliothèque", current.material);
        ui.label(RichText::new(text).color(color::muted()));
        return None;
    };
    let mut next = current.clone();
    ui.label(RichText::new(&material.name_fr).strong());
    let physics = library.physics(material, current.wet);
    ui.label(format!(
        "{:.0} kg/m³ · frottement {:.2} · rebond {:.2}",
        physics.density.value, physics.friction.value, physics.restitution.value
    ));
    ui.horizontal(|ui| {
        let label = library
            .finishes()
            .iter()
            .find(|f| f.id == current.finish)
            .map_or(current.finish.as_str(), |f| f.name_fr.as_str());
        egui::ComboBox::from_id_salt("matter_finish")
            .selected_text(label)
            .show_ui(ui, |ui| {
                for finish in library.finishes() {
                    ui.selectable_value(&mut next.finish, finish.id.clone(), &finish.name_fr);
                }
            });
        ui.checkbox(&mut next.wet, "Mouillé");
    });
    (next != *current).then_some(next)
}
