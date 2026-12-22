//! « Gaz » dans l'inspecteur (phase 156) : lire et régler la pression d'un volume, ouvrir une
//! vanne, commander un vérin. Mêmes commandes annulables que les outils MCP `gas_*`.

use egui::{DragValue, RichText, Slider, Ui};
use se_command::EntityId;
use se_ecs::{GasLink, GasPiston, GasVolume};
use se_gas::{
    IgniteRequest, LinkRequest, PistonRequest, Plan, PumpRequest, VolumeRequest, describe_state,
    ignite_command, link_command, piston_command, volume_command,
};

use super::Viewer;
use crate::state::Severity;
use crate::theme::{self, color};

/// Gaz proposés d'un clic : nom affiché et identifiant.
const COMMON: [(&str, &str); 5] = [
    ("Air", "air"),
    ("Hélium", "helium_gas"),
    ("Oxygène", "oxygen_gas"),
    ("Méthane", "methane"),
    ("Propane", "propane"),
];

impl Viewer<'_> {
    /// Entrées du menu « Autre » de la hiérarchie ; `true` si l'une est choisie.
    pub(super) fn gas_create_ui(&mut self, ui: &mut Ui) -> bool {
        let mut kind = None;
        for (label, wanted) in [
            ("Air d'une pièce", "room"),
            ("Réservoir d'air comprimé", "tank"),
            ("Ballon d'hélium", "balloon"),
        ] {
            if ui.button(label).clicked() {
                kind = Some(wanted);
            }
        }
        let piston = ui.button("Vérin").clicked();
        if let Some(kind) = kind {
            let request = VolumeRequest {
                kind: Some(kind.to_owned()),
                position: Some([0.0, 1.0, 0.0]),
                ..VolumeRequest::default()
            };
            let plan = volume_command(&mut self.state.engine.world, request);
            self.run_gas(plan);
        }
        if piston {
            let plan = piston_command(&mut self.state.engine.world, PistonRequest::default());
            self.run_gas(plan);
        }
        kind.is_some() || piston
    }

    pub(super) fn gas_ui(&mut self, ui: &mut Ui, id: EntityId, entity: bevy_ecs::entity::Entity) {
        let world = &self.state.engine.world;
        if let Some(volume) = world.get::<GasVolume>(entity).cloned() {
            self.gas_volume_ui(ui, id, &volume);
        } else if let Some(link) = world.get::<GasLink>(entity).copied() {
            self.gas_link_ui(ui, id, link);
        } else if let Some(piston) = world.get::<GasPiston>(entity).copied() {
            self.gas_piston_ui(ui, id, piston);
        }
    }

    fn gas_volume_ui(&mut self, ui: &mut Ui, id: EntityId, volume: &GasVolume) {
        theme::section(ui, "Gaz");
        let world = &mut self.state.engine.world;
        let Ok(state) = describe_state(world, Some(id)) else {
            return;
        };
        let Some(now) = state["volumes"].get(0) else {
            for problem in state["problems"].as_array().into_iter().flatten() {
                ui.label(RichText::new(problem.as_str().unwrap_or_default()).color(color::muted()));
            }
            return;
        };
        let number = |key: &str| now[key].as_f64().unwrap_or_default();
        if volume.burst {
            ui.label(RichText::new("La paroi a cédé").strong());
        }
        for gas in now["gases"].as_array().into_iter().flatten() {
            ui.label(format!(
                "{} : {:.4} kg ({:.1} %)",
                gas["name"].as_str().unwrap_or_default(),
                gas["kg"].as_f64().unwrap_or_default(),
                gas["percent"].as_f64().unwrap_or_default()
            ));
        }
        if let Some(limit) = now["bursts_at_bars"].as_f64() {
            ui.label(format!("La paroi cède à {limit:.2} bars"));
        }
        let mut change = None;
        ui.horizontal(|ui| {
            let mut bars = number("pressure_bars");
            let field = DragValue::new(&mut bars)
                .speed(0.05)
                .range(-1.0..=2000.0)
                .suffix(" bars");
            if ui.add(field).changed() {
                change = Some(VolumeRequest {
                    pressure: Some(bars),
                    ..VolumeRequest::default()
                });
            }
            let mut celsius = number("temperature_celsius");
            let field = DragValue::new(&mut celsius)
                .range(-200.0..=3000.0)
                .suffix(" °C");
            if ui.add(field).changed() {
                change = Some(VolumeRequest {
                    temperature: Some(celsius),
                    ..VolumeRequest::default()
                });
            }
            let mut watts = volume.heating;
            let field = DragValue::new(&mut watts).speed(10.0).suffix(" W");
            if ui.add(field).changed() {
                change = Some(VolumeRequest {
                    heating: Some(watts),
                    ..VolumeRequest::default()
                });
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (label, gas) in COMMON {
                if ui.button(label).clicked() {
                    change = Some(VolumeRequest {
                        gas: Some(gas.to_owned()),
                        ..VolumeRequest::default()
                    });
                }
            }
        });
        let light = now["flammable"]["explosive"] == true && ui.button("Étincelle").clicked();
        let hole = ui.button("Percer un trou").clicked();
        let world = &mut self.state.engine.world;
        let plan = if let Some(change) = change {
            volume_command(
                world,
                VolumeRequest {
                    id: Some(id),
                    ..change
                },
            )
        } else if light {
            ignite_command(world, IgniteRequest { id })
        } else if hole {
            link_command(
                world,
                LinkRequest {
                    from: Some(id),
                    ..LinkRequest::default()
                },
            )
        } else {
            return;
        };
        self.run_gas(plan);
    }

    fn gas_link_ui(&mut self, ui: &mut Ui, id: EntityId, link: GasLink) {
        theme::section(ui, "Ouverture");
        let mut change = LinkRequest {
            id: Some(id),
            ..LinkRequest::default()
        };
        let mut open = link.open;
        if ui
            .add(Slider::new(&mut open, 0.0..=1.0).text("Vanne ouverte"))
            .changed()
        {
            change.open = Some(open);
        }
        let mut one_way = link.one_way;
        if ui.checkbox(&mut one_way, "Clapet anti-retour").changed() {
            change.one_way = Some(one_way);
        }
        if let Some(pump) = link.pump {
            let mut on = pump.on;
            if ui.checkbox(&mut on, "Pompe en marche").changed() {
                change.pump = Some(PumpRequest {
                    on: Some(on),
                    ..PumpRequest::default()
                });
            }
        }
        if change.open.is_some() || change.one_way.is_some() || change.pump.is_some() {
            let plan = link_command(&mut self.state.engine.world, change);
            self.run_gas(plan);
        }
    }

    fn gas_piston_ui(&mut self, ui: &mut Ui, id: EntityId, piston: GasPiston) {
        theme::section(ui, "Vérin");
        let push = f64::from(piston.pressure) * piston.area(true);
        ui.label(match piston.chamber {
            Some(chamber) => format!("Poussé par le volume {chamber} : {:.0} N", piston.force),
            None => format!("Pousse avec {push:.0} N"),
        });
        let mut change = PistonRequest {
            id: Some(id),
            ..PistonRequest::default()
        };
        let mut bars = f64::from(piston.pressure) / 1e5;
        ui.horizontal(|ui| {
            let field = DragValue::new(&mut bars)
                .speed(0.05)
                .range(0.0..=2000.0)
                .suffix(" bars");
            if piston.chamber.is_none() && ui.add(field).changed() {
                change.pressure = Some(bars);
            }
            for (label, drive) in [("Sortir", 1.0), ("Arrêter", 0.0), ("Rentrer", -1.0)] {
                if ui.button(label).clicked() {
                    change.drive = Some(drive);
                }
            }
        });
        if change.pressure.is_some() || change.drive.is_some() {
            let plan = piston_command(&mut self.state.engine.world, change);
            self.run_gas(plan);
        }
    }

    fn run_gas(&mut self, plan: Result<Plan, String>) {
        match plan {
            Ok(plan) => {
                self.state.execute(plan.command);
            }
            Err(e) => self.state.say(Severity::Error, e),
        }
    }
}
