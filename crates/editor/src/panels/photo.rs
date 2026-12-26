//! « Appareil photo » dans l'inspecteur d'une caméra 3D (phase 210) : quatre boutons suffisent,
//! les réglages fins restent en dessous. Même commande annulable que l'outil MCP `photo_camera`.

use egui::{RichText, Ui};
use se_command::{Command, EntityId};
use se_ecs::entity::Entity;
use se_ecs::{Camera3d, PhotoCamera, PhotoPreset, PhotoResult};
use serde_json::json;

use super::Viewer;
use crate::state::Severity;
use crate::theme;

/// Ce que donne chaque bouton.
const fn hint(preset: PhotoPreset) -> &'static str {
    match preset {
        PhotoPreset::Game => "Image nette partout, qui s'adapte à la lumière comme l'œil",
        PhotoPreset::Portrait => "85 mm à f/1,8 : le sujet net, le fond flou",
        PhotoPreset::Landscape => "24 mm à f/11 : grand-angle, net du premier plan à l'horizon",
        PhotoPreset::Cinema => {
            "Objectif anamorphique de 50 mm et pose de 1/48 s : flous étirés, mouvements filés"
        }
    }
}

impl Viewer<'_> {
    pub(super) fn photo_ui(&mut self, ui: &mut Ui, id: EntityId, entity: Entity) {
        let world = &self.state.engine.world;
        if world.get::<Camera3d>(entity).is_none() {
            return;
        }
        let current = world.get::<PhotoCamera>(entity).cloned();
        let last = world.get_resource::<PhotoResult>().map(|r| r.0.sentence());
        theme::section(ui, "Appareil photo");
        let mut tool = None;
        ui.horizontal_wrapped(|ui| {
            for preset in PhotoPreset::ALL {
                let here = current.as_ref() == Some(&preset.camera());
                let button = ui.selectable_label(here, preset.label());
                if button.on_hover_text(hint(preset)).clicked() {
                    tool = Some(json!({ "id": id.0, "look": preset.name() }));
                }
            }
        });
        if current.is_some() {
            if ui.button("Revenir à la caméra ordinaire").clicked() {
                self.state.execute(Command::RemoveComponent {
                    id,
                    name: "PhotoCamera".to_owned(),
                });
            }
        } else {
            ui.label(RichText::new("Caméra ordinaire : un bouton la règle toute seule.").small());
        }
        if let Some(last) = last {
            ui.label(RichText::new(format!("Dernière photo : {last}")).small());
        }
        if let Some(args) = tool
            && let Err(e) = self.state.run_tool("photo_camera", args)
        {
            self.state.say(Severity::Error, e);
        }
    }
}
