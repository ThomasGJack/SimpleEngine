//! « Chaleur et feu » dans l'inspecteur (phase 154) : allumer, chauffer, éteindre et lire la
//! température. Mêmes commandes annulables que les outils MCP `heat_object` et `heat_spray`.

use egui::Ui;
use se_command::{EntityId, MatterLibrary};
use se_ecs::{Heat, HeatSource, LiquidTank, RealMaterial};
use se_heat::{HeatRequest, Plan, SprayRequest, heat_command, spray_command};

use super::Viewer;
use crate::state::Severity;
use crate::theme;

/// Eau versée par le bouton « Éteindre » (L).
const BUCKET: f32 = 50.0;

impl Viewer<'_> {
    pub(super) fn heat_ui(&mut self, ui: &mut Ui, id: EntityId, entity: bevy_ecs::entity::Entity) {
        let world = &self.state.engine.world;
        let material = match (
            world.get::<LiquidTank>(entity),
            world.get::<RealMaterial>(entity),
        ) {
            (Some(tank), _) => tank.layers.last().map(|l| l.liquid.clone()),
            (None, m) => m.map(|m| m.material.clone()),
        };
        let Some(material) = material else {
            return;
        };
        let burns = MatterLibrary::of(world)
            .ok()
            .and_then(|l| l.thermal(&material).ok())
            .is_some_and(|t| t.fuel.is_some());
        let heat = world.get::<Heat>(entity).cloned();
        let heated = world.get::<HeatSource>(entity).is_some();
        theme::section(ui, "Chaleur et feu");
        if let Some(h) = &heat {
            ui.label(format!(
                "{:.0} °C, surface à {:.0} °C",
                h.temperature - 273.15,
                h.surface - 273.15
            ));
            if h.burning() {
                ui.label(format!("En flammes : {:.0} kW", h.power / 1000.0));
            }
            if h.remaining < 1.0 || h.strength < 1.0 {
                ui.label(format!(
                    "Reste {:.0} % de matière, {:.0} % de résistance",
                    h.remaining * 100.0,
                    h.strength * 100.0
                ));
            }
        }
        let mut change = None;
        let mut water = false;
        ui.horizontal_wrapped(|ui| {
            if burns && ui.button("Allumer").clicked() {
                change = Some(HeatRequest {
                    ignite: true,
                    ..HeatRequest::default()
                });
            }
            if heat.as_ref().is_some_and(Heat::burning) && ui.button("Éteindre").clicked() {
                water = true;
            }
            if ui.button("Chauffer").clicked() {
                change = Some(HeatRequest {
                    watts: Some(self.ui_state.heat_watts),
                    ..HeatRequest::default()
                });
            }
            ui.add(
                egui::DragValue::new(&mut self.ui_state.heat_watts)
                    .range(-1e7..=1e7)
                    .suffix(" W"),
            );
            if heated && ui.button("Arrêter").clicked() {
                change = Some(HeatRequest {
                    stop: true,
                    ..HeatRequest::default()
                });
            }
            if heat.is_some() && ui.button("Remettre à 20 °C").clicked() {
                change = Some(HeatRequest {
                    start_celsius: Some(20.0),
                    ..HeatRequest::default()
                });
            }
        });
        let world = &mut self.state.engine.world;
        if let Some(change) = change {
            let plan = heat_command(
                world,
                &HeatRequest {
                    id: Some(id),
                    ..change
                },
            );
            self.run_heat(plan);
        } else if water {
            let plan = spray_command(
                world,
                &SprayRequest {
                    target: Some(id),
                    liters: Some(BUCKET),
                    ..SprayRequest::default()
                },
            );
            self.run_heat(plan);
        }
    }

    fn run_heat(&mut self, plan: Result<Plan, String>) {
        match plan {
            Ok(plan) => {
                self.state.execute(plan.command);
            }
            Err(e) => self.state.say(Severity::Error, e),
        }
    }
}
