//! « Vent » dans l'inspecteur (phase 158) : force en Beaufort, direction, rafales, sol, sources
//! locales. Mêmes commandes annulables que les outils MCP `set_wind` et `wind_source`.

use egui::Ui;
use glam::Vec2;
use se_command::EntityId;
use se_ecs::{Environment, Transform3d, WindSource};
use se_wind::{
    ClothRequest, Plan, SourceRequest, WindField, WindRequest, beaufort_speed, cloth_command,
    source_command, speed_beaufort, wind_command,
};

use super::Viewer;
use crate::state::Severity;
use crate::theme;

const FROM: [&str; 8] = [
    "nord",
    "nord-est",
    "est",
    "sud-est",
    "sud",
    "sud-ouest",
    "ouest",
    "nord-ouest",
];
const GROUNDS: [&str; 5] = ["mer", "plaine", "campagne", "foret", "ville"];

impl Viewer<'_> {
    /// Boutons de création, dans la hiérarchie.
    pub(super) fn wind_create_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let world = &mut self.state.engine.world;
            let mut plan = None;
            for (label, kind) in [("+ Ventilateur", "fan"), ("+ Tornade", "tornado")] {
                if ui.button(label).clicked() {
                    let request = SourceRequest {
                        kind: Some(kind.to_owned()),
                        ..SourceRequest::default()
                    };
                    plan = Some(source_command(world, request));
                }
            }
            if ui.button("+ Drapeau").clicked() {
                let request = ClothRequest {
                    position: Some([0.0, 4.0, 0.0]),
                    ..ClothRequest::default()
                };
                plan = Some(cloth_command(world, request));
            }
            if let Some(plan) = plan {
                self.run_wind(plan);
            }
        });
    }

    pub(super) fn wind_ui(&mut self, ui: &mut Ui, id: EntityId, entity: bevy_ecs::entity::Entity) {
        let world = &self.state.engine.world;
        let environment = world.get::<Environment>(entity).copied();
        let source = world.get::<WindSource>(entity).copied();
        if environment.is_none() && source.is_none() {
            return;
        }
        theme::section(ui, "Vent");
        if let Some(environment) = environment
            && let Some(change) = general_ui(ui, &environment)
        {
            let plan = wind_command(&mut self.state.engine.world, &change);
            self.run_wind(plan);
        }
        if let Some(source) = source {
            let mut on = source.on;
            if ui.checkbox(&mut on, "En marche").changed() {
                let request = SourceRequest {
                    id: Some(id),
                    on: Some(on),
                    ..SourceRequest::default()
                };
                let plan = source_command(&mut self.state.engine.world, request);
                self.run_wind(plan);
            }
        }
        let world = &self.state.engine.world;
        if let (Some(field), Some(t)) = (
            world.get_resource::<WindField>(),
            world.get::<Transform3d>(entity),
        ) {
            let speed = field.at(t.translation).length();
            ui.label(format!("Mesuré ici : {speed:.1} m/s"));
        }
    }

    fn run_wind(&mut self, plan: Result<Plan, String>) {
        match plan {
            Ok(plan) => {
                self.state.execute(plan.command);
            }
            Err(e) => self.state.say(Severity::Error, e),
        }
    }
}

/// Réglages du vent général ; renvoie le changement demandé.
fn general_ui(ui: &mut Ui, environment: &Environment) -> Option<WindRequest> {
    let mut change = None;
    let speed = Vec2::from(environment.wind).length();
    let current = speed_beaufort(speed);
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("vent_force")
            .selected_text(format!("Force {current} ({speed:.0} m/s)"))
            .show_ui(ui, |ui| {
                for force in 0..=12u32 {
                    let text = format!("Force {force} ({:.0} m/s)", beaufort_speed(force as f32));
                    if ui.selectable_label(force == current, text).clicked() {
                        change = Some(WindRequest {
                            beaufort: Some(force as f32),
                            ..WindRequest::default()
                        });
                    }
                }
            });
        egui::ComboBox::from_id_salt("vent_origine")
            .selected_text("Vient de…")
            .show_ui(ui, |ui| {
                for from in FROM {
                    if ui.selectable_label(false, from).clicked() {
                        change = Some(WindRequest {
                            from: Some(from.to_owned()),
                            ..WindRequest::default()
                        });
                    }
                }
            });
        egui::ComboBox::from_id_salt("vent_sol")
            .selected_text("Sol…")
            .show_ui(ui, |ui| {
                for ground in GROUNDS {
                    if ui.selectable_label(false, ground).clicked() {
                        change = Some(WindRequest {
                            ground: Some(ground.to_owned()),
                            ..WindRequest::default()
                        });
                    }
                }
            });
    });
    let mut gusts = environment.gusts > 0.0;
    if ui.checkbox(&mut gusts, "Rafales").changed() {
        change = Some(WindRequest {
            gusts: Some(f32::from(u8::from(gusts))),
            ..WindRequest::default()
        });
    }
    change
}
