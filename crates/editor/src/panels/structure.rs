//! « Structure porteuse » (phase 160) : créer un immeuble ou un élément, voir sa charge, le
//! régler, le réparer, déblayer. Mêmes commandes annulables que les outils MCP `structure_*`.

use bevy_ecs::entity::Entity;
use egui::{RichText, Ui};
use se_command::EntityId;
use se_destruction::structure::build::{
    ClearRequest, StructureKind, StructureRequest, clear_command, structure_command,
};
use se_destruction::structure::step::Structures;
use se_destruction::{Fallen, Rubble, StructurePart};
use se_physics::{Collider3d, ColliderShape3d};

use super::Viewer;
use crate::theme::{self, color};

const KINDS: [(&str, StructureKind); 6] = [
    ("Immeuble de 5 étages", StructureKind::Building),
    ("Mur porteur", StructureKind::Wall),
    ("Poteau", StructureKind::Post),
    ("Poutre", StructureKind::Beam),
    ("Dalle", StructureKind::Slab),
    ("Constructions des joueurs", StructureKind::Pieces),
];

impl Viewer<'_> {
    /// Entrées du menu « Autre » de la hiérarchie ; `true` si l'une est choisie.
    pub(super) fn structure_create_ui(&mut self, ui: &mut Ui) -> bool {
        let mut picked = false;
        ui.menu_button("Structure porteuse", |ui| {
            for (label, kind) in KINDS {
                if ui.button(label).clicked() {
                    picked = true;
                    self.run_structure(&StructureRequest {
                        kind: Some(kind),
                        ..StructureRequest::default()
                    });
                }
            }
            ui.separator();
            if ui.button("Tout remettre en place").clicked() {
                picked = true;
                self.run_structure(&StructureRequest {
                    repair: true,
                    ..StructureRequest::default()
                });
            }
            if ui.button("Déblayer les débris").clicked() {
                picked = true;
                let world = &mut self.state.engine.world;
                let plan = clear_command(world, &ClearRequest::default()).map(|(plan, _)| plan);
                self.run_destruction(plan);
            }
        });
        picked
    }

    fn run_structure(&mut self, request: &StructureRequest) {
        let registry = self.state.engine.registry.clone();
        let made = structure_command(&mut self.state.engine.world, &registry, request);
        self.run_destruction(made.map(|m| m.plan));
    }

    pub(super) fn structure_ui(&mut self, ui: &mut Ui, id: EntityId, entity: Entity) {
        let world = &self.state.engine.world;
        let part = world.get::<StructurePart>(entity).cloned();
        let boxed = world
            .get::<Collider3d>(entity)
            .is_some_and(|c| matches!(c.shape, ColliderShape3d::Box { .. }));
        let hurt = world.get::<Rubble>(entity).is_some() || world.get::<Fallen>(entity).is_some();
        if part.is_none() && (!boxed || hurt) {
            return;
        }
        theme::section(ui, "Structure porteuse");
        let mut change = None;
        if let Some(part) = part {
            let all = world.get_resource::<Structures>();
            if let Some(state) = all.and_then(|s| s.state(entity)) {
                ui.label(format!(
                    "Employé à {:.0} % de sa résistance, porte {:.0} kg",
                    100.0 * state.used,
                    state.carried_kg
                ));
            }
            let problem = all.and_then(|s| s.problems().find(|(e, _)| *e == entity));
            if let Some((_, text)) = problem {
                ui.label(RichText::new(text).color(color::muted()));
            }
            let mut load = part.load;
            let mut rebar = part.rebar * 100.0;
            ui.horizontal(|ui| {
                let drag = egui::DragValue::new(&mut load)
                    .range(0.0..=1e8)
                    .speed(10.0)
                    .suffix(" kg posés dessus");
                if ui.add(drag).changed() {
                    change = Some(StructureRequest {
                        load: Some(load),
                        ..StructureRequest::default()
                    });
                }
                let drag = egui::DragValue::new(&mut rebar)
                    .range(0.0..=8.0)
                    .speed(0.05)
                    .suffix(" % d'armatures");
                if part.rebar > 0.0 && ui.add(drag).changed() {
                    change = Some(StructureRequest {
                        rebar: Some(rebar / 100.0),
                        ..StructureRequest::default()
                    });
                }
            });
            let mut resting = part.resting;
            if ui.checkbox(&mut resting, "Posé sans scellement").changed() {
                change = Some(StructureRequest {
                    resting: Some(resting),
                    ..StructureRequest::default()
                });
            }
            if ui.button("Remettre en place").clicked() {
                change = Some(StructureRequest {
                    repair: true,
                    ..StructureRequest::default()
                });
            }
        } else if ui.button("Rendre porteur").clicked() {
            change = Some(StructureRequest::default());
        }
        if let Some(change) = change {
            self.run_structure(&StructureRequest {
                id: Some(id),
                ..change
            });
        }
    }
}
