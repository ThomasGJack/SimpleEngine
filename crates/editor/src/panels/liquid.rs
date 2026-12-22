//! « Liquide réel » dans l'inspecteur (phase 153) : remplir une cuve, changer le liquide d'une
//! étendue. Mêmes commandes annulables que les outils MCP `liquid_tank` et `liquid_surface`.
//! Phase 161 : eau qui coule, sources et vannes (`liquid_flow`, `liquid_source`, `liquid_gate`).

use egui::{RichText, Ui};
use se_command::{EntityId, MatterLibrary};
use se_ecs::{LiquidFlow, LiquidGate, LiquidSource, LiquidTank, Water};
use se_liquid::{
    FlowRequest, GateRequest, OutletRequest, Plan, Pour, SourceRequest, SurfaceRequest,
    TankRequest, flow_command, gate_command, source_command, surface_command, tank_command,
};
use se_matter::Library;

use super::Viewer;
use crate::state::Severity;
use crate::theme::{self, color};

/// Nombre de résultats montrés.
const SHOWN: usize = 10;

/// Recherche en cours.
pub struct LiquidPicker {
    text: String,
    liters: f64,
}

impl Default for LiquidPicker {
    fn default() -> Self {
        Self {
            text: String::new(),
            liters: 1.0,
        }
    }
}

fn name_of(library: &Library, id: &str) -> String {
    library
        .material(id)
        .map_or_else(|_| format!("{id} (inconnu)"), |m| m.name_fr.clone())
}

impl Viewer<'_> {
    /// Entrées du menu « Autre » de la hiérarchie ; `true` si l'une est choisie.
    pub(super) fn liquid_create_ui(&mut self, ui: &mut Ui) -> bool {
        let tank = ui.button("Cuve d'eau").clicked();
        let surface = ui.button("Étendue d'eau").clicked();
        if tank {
            let request = TankRequest {
                contents: Some(vec![Pour {
                    liquid: "water".to_owned(),
                    liters: 500.0,
                }]),
                ..TankRequest::default()
            };
            let plan = tank_command(&mut self.state.engine.world, request);
            self.run_liquid(plan);
        }
        if surface {
            let plan = surface_command(&mut self.state.engine.world, SurfaceRequest::default());
            self.run_liquid(plan);
        }
        let mut plan = None;
        let world = &mut self.state.engine.world;
        if (ui.button("Eau qui coule"))
            .on_hover_text("Suit le terrain, contourne les murs et inonde. Ajoutez une source.")
            .clicked()
        {
            plan = Some(flow_command(world, FlowRequest::default()));
        }
        if ui.button("Source d'eau").clicked() {
            plan = Some(source_command(world, SourceRequest::default()));
        }
        if ui.button("Vanne").clicked() {
            plan = Some(gate_command(world, GateRequest::default()));
        }
        let moving = plan.is_some();
        if let Some(plan) = plan {
            self.run_liquid(plan);
        }
        tank || surface || moving
    }

    /// Réglages d'une étendue qui coule, d'une source ou d'une vanne.
    fn moving_liquid_ui(&mut self, ui: &mut Ui, id: EntityId, entity: bevy_ecs::entity::Entity) {
        let world = &mut self.state.engine.world;
        let mut plan = None;
        if let Some(flow) = world.get::<LiquidFlow>(entity).cloned() {
            theme::section(ui, "Liquide réel");
            if let Ok(library) = MatterLibrary::of(world) {
                ui.label(RichText::new(name_of(&library, &flow.liquid)).strong());
                if let Some(liquid) = self.pick_liquid(ui, &library) {
                    plan = Some(FlowRequest {
                        liquid: Some(liquid),
                        ..FlowRequest::default()
                    });
                }
            }
            let mut erosion = flow.erosion;
            let slider = egui::Slider::new(&mut erosion, 0.0..=60.0)
                .logarithmic(true)
                .text("Érosion");
            let changed = ui
                .add(slider)
                .on_hover_text("0 : jamais. 1 : comme dans la réalité. 60 : une heure par minute.");
            if changed.changed() {
                plan = Some(FlowRequest {
                    erosion: Some(erosion),
                    ..FlowRequest::default()
                });
            }
            if ui.button("Remettre comme au départ").clicked() {
                plan = Some(FlowRequest {
                    reset: true,
                    ..FlowRequest::default()
                });
            }
            if let Some(request) = plan {
                let world = &mut self.state.engine.world;
                let plan = flow_command(
                    world,
                    FlowRequest {
                        id: Some(id),
                        ..request
                    },
                );
                self.run_liquid(plan);
            }
        } else if let Some(source) = world.get::<LiquidSource>(entity).cloned() {
            theme::section(ui, "Liquide réel");
            let mut request = SourceRequest {
                id: Some(id),
                ..SourceRequest::default()
            };
            let mut liters = source.rate * 1000.0;
            let drag = ui.add(
                egui::DragValue::new(&mut liters)
                    .suffix(" L/s")
                    .prefix("Débit : "),
            );
            if drag.changed() {
                request.liters_per_second = Some(liters);
            }
            let mut open = source.open;
            if ui.checkbox(&mut open, "En marche").changed() {
                request.open = Some(open);
            }
            if request.liters_per_second.is_some() || request.open.is_some() {
                let plan = source_command(&mut self.state.engine.world, request);
                self.run_liquid(plan);
            }
        } else if let Some(gate) = world.get::<LiquidGate>(entity) {
            let mut opening = gate.opening;
            theme::section(ui, "Liquide réel");
            let slider = egui::Slider::new(&mut opening, 0.0..=1.0).text("Vanne ouverte");
            if ui.add(slider).changed() {
                let request = GateRequest {
                    id: Some(id),
                    opening: Some(opening),
                    ..GateRequest::default()
                };
                let plan = gate_command(&mut self.state.engine.world, request);
                self.run_liquid(plan);
            }
        }
    }

    pub(super) fn liquid_ui(
        &mut self,
        ui: &mut Ui,
        id: EntityId,
        entity: bevy_ecs::entity::Entity,
    ) {
        self.moving_liquid_ui(ui, id, entity);
        let world = &self.state.engine.world;
        let tank = world.get::<LiquidTank>(entity).cloned();
        let water = world.get::<Water>(entity).cloned();
        if tank.is_none() && water.is_none() {
            return;
        }
        let Ok(library) = MatterLibrary::of(world) else {
            return;
        };
        theme::section(ui, "Liquide réel");
        let mut plan = None;
        if let Some(tank) = &tank {
            for layer in tank.layers.iter().rev() {
                let name = name_of(&library, &layer.liquid);
                ui.label(format!("{name} : {:.2} L", layer.volume * 1000.0));
            }
            let mut change = None;
            ui.horizontal(|ui| {
                if ui.button("Vider").clicked() {
                    change = Some(TankRequest {
                        contents: Some(Vec::new()),
                        ..TankRequest::default()
                    });
                }
                if let Some(outlet) = &tank.outlet {
                    let mut open = outlet.open;
                    if ui.checkbox(&mut open, "Robinet ouvert").changed() {
                        change = Some(TankRequest {
                            outlet: Some(OutletRequest {
                                open: Some(open),
                                ..OutletRequest::default()
                            }),
                            ..TankRequest::default()
                        });
                    }
                }
                ui.add(
                    egui::DragValue::new(&mut self.ui_state.liquid.liters)
                        .range(0.001..=1e6)
                        .suffix(" L à verser"),
                );
            });
            if let Some(change) = change {
                plan = Some(tank_command(
                    &mut self.state.engine.world,
                    TankRequest {
                        id: Some(id),
                        ..change
                    },
                ));
            }
        } else if let Some(water) = &water {
            ui.label(RichText::new(name_of(&library, &water.liquid)).strong());
        }
        if let Some(liquid) = self.pick_liquid(ui, &library) {
            let world = &mut self.state.engine.world;
            plan = Some(if tank.is_some() {
                let pour = Pour {
                    liquid,
                    liters: self.ui_state.liquid.liters,
                };
                tank_command(
                    world,
                    TankRequest {
                        id: Some(id),
                        add: vec![pour],
                        ..TankRequest::default()
                    },
                )
            } else {
                surface_command(
                    world,
                    SurfaceRequest {
                        id: Some(id),
                        liquid: Some(liquid),
                        ..SurfaceRequest::default()
                    },
                )
            });
        }
        if let Some(plan) = plan {
            self.run_liquid(plan);
        }
    }

    /// Champ de recherche ; renvoie le liquide cliqué.
    fn pick_liquid(&mut self, ui: &mut Ui, library: &Library) -> Option<String> {
        ui.add(
            egui::TextEdit::singleline(&mut self.ui_state.liquid.text)
                .hint_text("eau de mer, huile, miel, mercure…")
                .desired_width(f32::INFINITY),
        );
        if self.ui_state.liquid.text.trim().is_empty() {
            return None;
        }
        let found = library.search(&self.ui_state.liquid.text, Some("liquid"));
        let mut picked = None;
        for liquid in found.iter().take(SHOWN) {
            if ui.button(&liquid.name_fr).clicked() {
                picked = Some(liquid.id.clone());
            }
        }
        if found.is_empty() {
            let text = RichText::new("aucun liquide de ce nom").small();
            ui.label(text.color(color::muted()));
        }
        picked
    }

    fn run_liquid(&mut self, plan: Result<Plan, String>) {
        match plan {
            Ok(plan) => {
                self.ui_state.liquid.text.clear();
                self.state.execute(plan.command);
            }
            Err(e) => self.state.say(Severity::Error, e),
        }
    }
}
