//! Panneau « Alliage » (phase 74) : éditeur des couches du `Material3d` sélectionné.
//!
//! Description libre (même analyse que l'outil MCP `layered_material_from_text`), puis la
//! pile de couches de bas en haut : ajout, suppression, ordre, nature, masque, couleur,
//! quantité, échelle, douceur. Chaque modification passe par `Command::SetComponent`
//! (annulable) ; pendant qu'un curseur est tiré, la valeur n'est validée qu'au relâchement.

use egui::{RichText, Ui};
use se_command::{Command, EntityId};
use se_ecs::{
    LayerKind, LayerMask, MAX_MATERIAL_LAYERS, Material3d, MaterialLayer,
    layered_material_from_text,
};

use crate::theme::color;

use super::Viewer;

/// État du panneau.
#[derive(Default)]
pub struct LayersPanel {
    /// Description libre en cours de saisie.
    text: String,
    /// Copie en cours d'édition (entité, matériau) ; validée au relâchement de la souris.
    pending: Option<(EntityId, Material3d)>,
    /// Dernier message (mots ignorés, erreur).
    message: String,
}

/// Action sur la pile demandée par un bouton.
enum StackOp {
    Up(usize),
    Remove(usize),
}

/// Réglages d'une couche ; `true` si une valeur a changé.
fn layer_controls(ui: &mut Ui, i: usize, l: &mut MaterialLayer) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(("alliage_kind", i))
        .selected_text(l.kind.name())
        .show_ui(ui, |ui| {
            for kind in LayerKind::ALL {
                changed |= ui
                    .selectable_value(&mut l.kind, *kind, kind.name())
                    .changed();
            }
        });
    egui::ComboBox::from_id_salt(("alliage_mask", i))
        .selected_text(l.mask.name())
        .show_ui(ui, |ui| {
            for mask in LayerMask::ALL {
                changed |= ui
                    .selectable_value(&mut l.mask, *mask, mask.name())
                    .changed();
            }
        });
    let mut rgb = l.effective_color();
    ui.horizontal(|ui| {
        ui.label("couleur");
        if ui.color_edit_button_rgb(&mut rgb).changed() {
            l.color = Some(rgb);
            changed = true;
        }
        if l.color.is_some() && ui.small_button("défaut").clicked() {
            l.color = None;
            changed = true;
        }
    });
    changed |= ui
        .add(egui::Slider::new(&mut l.amount, 0.0..=1.0).text("quantité"))
        .changed();
    let relative = matches!(l.mask, LayerMask::Bottom | LayerMask::Above);
    if relative {
        l.scale = l.scale.min(1.0);
        changed |= ui
            .add(egui::Slider::new(&mut l.scale, 0.01..=1.0).text("part de la hauteur"))
            .changed();
    } else if l.mask == LayerMask::Splash {
        l.scale = l.scale.min(20.0);
        changed |= ui
            .add(egui::Slider::new(&mut l.scale, 0.05..=20.0).text("hauteur (m)"))
            .changed();
    } else {
        changed |= ui
            .add(
                egui::Slider::new(&mut l.scale, 0.1..=50.0)
                    .logarithmic(true)
                    .text("taches / m"),
            )
            .changed();
    }
    changed |= ui
        .add(egui::Slider::new(&mut l.softness, 0.0..=1.0).text("douceur"))
        .changed();
    changed
}

impl Viewer<'_> {
    fn set_material(&mut self, id: EntityId, m: &Material3d) {
        match (m.validate(), serde_json::to_value(m)) {
            (Ok(()), Ok(value)) => {
                self.state.execute(Command::SetComponent {
                    id,
                    name: "Material3d".into(),
                    value,
                });
            }
            (Err(e), _) => self.ui_state.layers.message = e,
            (_, Err(e)) => self.ui_state.layers.message = e.to_string(),
        }
    }

    pub(super) fn layers_ui(&mut self, ui: &mut Ui) {
        let Some(id) = self.state.selected else {
            ui.label(RichText::new("Sélectionnez une entité 3D.").color(color::muted()));
            return;
        };
        let live = self.state.entity(id).map(|e| {
            self.state
                .engine
                .world
                .get::<Material3d>(e)
                .cloned()
                .unwrap_or_default()
        });
        let Some(live) = live else {
            return;
        };
        ui.label(
            RichText::new(format!("Couches du matériau de l'entité {id}")).color(color::muted()),
        );
        ui.horizontal(|ui| {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.ui_state.layers.text)
                    .hint_text("« rouge vernie, rouillée sur le bas, couverte de poussière »"),
            );
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button("Appliquer").clicked() || enter {
                let parsed = layered_material_from_text(&self.ui_state.layers.text);
                self.ui_state.layers.pending = None;
                if parsed.recognized.is_empty() {
                    self.ui_state.layers.message = "aucun mot reconnu".into();
                } else {
                    self.ui_state.layers.message = if parsed.ignored.is_empty() {
                        String::new()
                    } else {
                        format!("mots ignorés : {}", parsed.ignored.join(", "))
                    };
                    self.set_material(id, &parsed.value);
                }
            }
        });
        if !self.ui_state.layers.message.is_empty() {
            ui.label(RichText::new(&self.ui_state.layers.message).color(color::warn()));
        }
        ui.separator();
        let mut m = match &self.ui_state.layers.pending {
            Some((pid, m)) if *pid == id => m.clone(),
            _ => live.clone(),
        };
        let mut changed = false;
        let mut op = None;
        // Affichée du haut de la pile vers le bas, comme des calques.
        for i in (0..m.layers.len()).rev() {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{} · {}", i + 1, m.layers[i].kind.name())).strong(),
                    );
                    if i + 1 < m.layers.len() && ui.small_button("monter").clicked() {
                        op = Some(StackOp::Up(i));
                    }
                    if ui.small_button("retirer").clicked() {
                        op = Some(StackOp::Remove(i));
                    }
                });
                changed |= layer_controls(ui, i, &mut m.layers[i]);
            });
        }
        if m.layers.len() < MAX_MATERIAL_LAYERS {
            ui.horizontal_wrapped(|ui| {
                ui.label("ajouter :");
                for kind in LayerKind::ALL {
                    if ui.small_button(kind.name()).clicked() {
                        m.layers.push(MaterialLayer::new(*kind));
                        changed = true;
                    }
                }
            });
        }
        match op {
            Some(StackOp::Up(i)) => {
                m.layers.swap(i, i + 1);
                changed = true;
            }
            Some(StackOp::Remove(i)) => {
                m.layers.remove(i);
                changed = true;
            }
            None => {}
        }
        let dragging = ui.input(|i| i.pointer.any_down());
        let editing = self
            .ui_state
            .layers
            .pending
            .as_ref()
            .is_some_and(|(pid, _)| *pid == id);
        if changed || editing {
            if dragging {
                self.ui_state.layers.pending = Some((id, m));
            } else {
                self.ui_state.layers.pending = None;
                if m != live {
                    self.set_material(id, &m);
                }
            }
        }
    }
}
