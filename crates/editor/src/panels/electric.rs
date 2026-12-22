//! « Électricité » dans l'inspecteur (phase 155) : poser un appareil, le relier à un autre, le
//! mettre en marche, le réparer et lire ses mesures. Mêmes commandes annulables que les outils
//! MCP `electric_device`, `electric_cable`, `electric_magnet` et `electric_strike`.

use bevy_ecs::entity::Entity;
use egui::Ui;
use se_command::EntityId;
use se_ecs::{Cable, Device, Electric, Magnet, Power, Transform3d};
use se_electric::{
    CableRequest, DeviceRequest, ElectricReport, MagnetRequest, Plan, StrikeRequest, cable_command,
    device_command, magnet_command, strike_command,
};
use serde_json::json;

use super::Viewer;
use crate::state::Severity;
use crate::theme;

/// Nom affiché, genre de l'appareil.
const KINDS: [(&str, &str); 13] = [
    ("Batterie", "battery"),
    ("Générateur", "generator"),
    ("Lampe", "lamp"),
    ("Moteur", "motor"),
    ("Chauffage", "heater"),
    ("Appareil électronique", "appliance"),
    ("Interrupteur", "switch"),
    ("Fusible", "fuse"),
    ("Disjoncteur", "breaker"),
    ("Transformateur", "transformer"),
    ("Électroaimant", "electromagnet"),
    ("Prise", "socket"),
    ("Résistance", "resistor"),
];

/// Réglage marche/arrêt d'un appareil : nom du champ, libellé, valeur.
fn control(device: &Device) -> Option<(&'static str, &'static str, bool)> {
    match device {
        Device::Generator { on, .. } => Some(("on", "En marche", *on)),
        Device::Switch { closed } | Device::Breaker { closed, .. } => {
            Some(("closed", "Laisse passer le courant", *closed))
        }
        _ => None,
    }
}

fn measures_ui(ui: &mut Ui, power: Option<&Power>) {
    let Some(p) = power else {
        ui.label("Lancez le jeu pour mesurer.");
        return;
    };
    ui.label(format!(
        "{:.1} V, {:.2} A, {:.1} W, {:.0} °C",
        p.volts,
        p.amps.abs(),
        p.watts.abs(),
        p.celsius
    ));
    if let Some(fault) = p.fault {
        ui.colored_label(theme::color::error(), fault.label());
    }
}

impl Viewer<'_> {
    /// Entrées du menu « Autre » de la hiérarchie ; `true` si l'une est choisie.
    pub(super) fn electric_create_ui(&mut self, ui: &mut Ui) -> bool {
        let world = &mut self.state.engine.world;
        let mut plan = None;
        ui.menu_button("Appareil électrique", |ui| {
            for (label, kind) in KINDS {
                if ui.button(label).clicked() {
                    let request = DeviceRequest {
                        kind: Some(kind.to_owned()),
                        position: Some([0.0, 1.0, 0.0]),
                        ..DeviceRequest::default()
                    };
                    plan = Some(device_command(world, &request));
                }
            }
        });
        if ui.button("Aimant").clicked() {
            let request = MagnetRequest {
                position: Some([0.0, 1.0, 0.0]),
                ..MagnetRequest::default()
            };
            plan = Some(magnet_command(world, &request));
        }
        if ui.button("Foudre").clicked() {
            let request = StrikeRequest {
                position: Some([0.0; 3]),
                ..StrikeRequest::default()
            };
            plan = Some(strike_command(world, &request));
        }
        let chosen = plan.is_some();
        if let Some(plan) = plan {
            self.run_electric(plan);
        }
        chosen
    }

    pub(super) fn electric_ui(&mut self, ui: &mut Ui, id: EntityId, entity: Entity) {
        let world = &self.state.engine.world;
        let electric = world.get::<Electric>(entity).copied();
        let cable = world.get::<Cable>(entity).cloned();
        let magnet = world.get::<Magnet>(entity).copied();
        let power = world.get::<Power>(entity).copied();
        let placed = world.get::<Transform3d>(entity).is_some();
        // Un objet en métal peut aussi recevoir un câble.
        let joins = placed && self.ui_state.cable_from.is_some_and(|from| from != id);
        if electric.is_none() && cable.is_none() && magnet.is_none() && !joins {
            return;
        }
        theme::section(ui, "Électricité");
        let mut plan = None;
        if let Some(electric) = &electric {
            ui.label(se_electric::title(&electric.device));
            measures_ui(ui, power.as_ref());
            plan = self.device_ui(ui, id, electric, power.is_some_and(|p| p.fault.is_some()));
        }
        if let Some(cable) = &cable {
            measures_ui(ui, power.as_ref());
            plan = plan.or(self.cable_ui(ui, id, cable));
        }
        if let Some(magnet) = magnet {
            let mut tesla = magnet.tesla;
            ui.horizontal(|ui| {
                ui.label("Aimantation");
                let drag = egui::DragValue::new(&mut tesla)
                    .range(0.01..=1.6)
                    .speed(0.01)
                    .suffix(" T");
                if ui.add(drag).changed() {
                    let request = MagnetRequest {
                        id: Some(id),
                        tesla: Some(tesla),
                        ..MagnetRequest::default()
                    };
                    let world = &mut self.state.engine.world;
                    plan = Some(magnet_command(world, &request));
                }
            });
        }
        if electric.is_some() || joins {
            plan = plan.or(self.join_ui(ui, id));
        }
        for problem in self
            .state
            .engine
            .world
            .get_resource::<ElectricReport>()
            .map(|r| r.problems.clone())
            .unwrap_or_default()
        {
            if cable.is_some() && problem.contains(&format!(" {id} ")) {
                ui.colored_label(theme::color::error(), problem);
            }
        }
        if let Some(plan) = plan {
            self.run_electric(plan);
        }
    }

    fn device_ui(
        &mut self,
        ui: &mut Ui,
        id: EntityId,
        electric: &Electric,
        broken: bool,
    ) -> Option<Result<Plan, String>> {
        let mut request = None;
        if let Some((field, label, mut on)) = control(&electric.device)
            && ui.checkbox(&mut on, label).changed()
        {
            request = Some(DeviceRequest {
                values: [(field.to_owned(), json!(on))].into_iter().collect(),
                ..DeviceRequest::default()
            });
        }
        let mut sealed = electric.sealed;
        if ui.checkbox(&mut sealed, "Étanche").changed() {
            request = Some(DeviceRequest {
                sealed: Some(sealed),
                ..DeviceRequest::default()
            });
        }
        if (electric.burnt || broken) && ui.button("Remplacer ou réarmer").clicked() {
            request = Some(DeviceRequest {
                repair: true,
                ..DeviceRequest::default()
            });
        }
        request.map(|r| {
            device_command(
                &mut self.state.engine.world,
                &DeviceRequest { id: Some(id), ..r },
            )
        })
    }

    fn cable_ui(
        &mut self,
        ui: &mut Ui,
        id: EntityId,
        cable: &Cable,
    ) -> Option<Result<Plan, String>> {
        let mut request = None;
        let mut section = cable.section;
        ui.horizontal(|ui| {
            ui.label("Section");
            let drag = egui::DragValue::new(&mut section)
                .range(0.05..=1000.0)
                .speed(0.1)
                .suffix(" mm²");
            if ui.add(drag).changed() {
                request = Some(CableRequest {
                    section: Some(section),
                    ..CableRequest::default()
                });
            }
        });
        let mut insulated = cable.insulated;
        if ui.checkbox(&mut insulated, "Gaine isolante").changed() {
            request = Some(CableRequest {
                insulated: Some(insulated),
                ..CableRequest::default()
            });
        }
        let mut cut = cable.cut;
        if ui.checkbox(&mut cut, "Coupé").changed() {
            request = Some(CableRequest {
                cut: Some(cut),
                ..CableRequest::default()
            });
        }
        let mut flexible = cable.strands > 0;
        if ui
            .checkbox(&mut flexible, "Cordon souple")
            .on_hover_text("Trop court ou tiré par un appareil, il casse brin par brin et chauffe.")
            .changed()
        {
            request = Some(CableRequest {
                flexible: Some(flexible),
                ..CableRequest::default()
            });
        }
        if cable.strands > 0 {
            let mut length = cable.length.unwrap_or(1.0);
            ui.horizontal(|ui| {
                ui.label("Longueur");
                let drag = egui::DragValue::new(&mut length)
                    .range(0.05..=10_000.0)
                    .speed(0.01)
                    .suffix(" m");
                if ui.add(drag).changed() {
                    request = Some(CableRequest {
                        length: Some(length),
                        ..CableRequest::default()
                    });
                }
            });
            ui.label(format!(
                "Brins cassés : {} sur {}",
                cable.broken, cable.strands
            ));
            if cable.broken > 0 && ui.button("Remplacer le cordon").clicked() {
                request = Some(CableRequest {
                    repair: true,
                    ..CableRequest::default()
                });
            }
        }
        request.map(|r| {
            cable_command(
                &mut self.state.engine.world,
                &CableRequest { id: Some(id), ..r },
            )
        })
    }

    /// Pose d'un câble en deux clics : « Relier à… » sur le premier, « Brancher ici » sur le second.
    fn join_ui(&mut self, ui: &mut Ui, id: EntityId) -> Option<Result<Plan, String>> {
        let mut plan = None;
        ui.horizontal_wrapped(|ui| match self.ui_state.cable_from {
            Some(from) if from != id => {
                if ui.button("Brancher ici").clicked() {
                    let request = CableRequest {
                        from: Some(from),
                        to: Some(id),
                        ..CableRequest::default()
                    };
                    plan = Some(cable_command(&mut self.state.engine.world, &request));
                    self.ui_state.cable_from = None;
                }
                if ui.button("Abandonner le câble").clicked() {
                    self.ui_state.cable_from = None;
                }
            }
            Some(_) => {
                ui.label("Sélectionnez l'autre appareil, puis « Brancher ici ».");
                if ui.button("Abandonner le câble").clicked() {
                    self.ui_state.cable_from = None;
                }
            }
            None => {
                if ui.button("Relier à…").clicked() {
                    self.ui_state.cable_from = Some(id);
                }
            }
        });
        plan
    }

    fn run_electric(&mut self, plan: Result<Plan, String>) {
        match plan {
            Ok(plan) => {
                self.state.execute(plan.command);
            }
            Err(e) => self.state.say(Severity::Error, e),
        }
    }
}
