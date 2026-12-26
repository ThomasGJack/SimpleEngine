//! « Corps » (phase 181) : corpulence, fermeté et tonus d'un personnage, vues d'étude, chutes de
//! référence et mesures. Mêmes commandes annulables que les outils MCP `body_*`.

use egui::{RichText, Slider, Ui};
use se_anim::falls::{FallOrder, ReferenceFall, stride_of};
use se_anim::flesh::{BodyGauges, BodyStudy, Flesh, FleshCalc, StudyView};
use se_anim::{ActiveRagdoll, AnimAssets};
use se_command::{Command, EntityId};
use se_ecs::Model3d;
use se_ecs::entity::Entity;

use super::Viewer;
use crate::state::Severity;
use crate::theme::{self, color};

const VIEWS: [(StudyView, &str); 5] = [
    (StudyView::Skin, "Peau"),
    (StudyView::Muscles, "Muscles"),
    (StudyView::Bones, "Squelette"),
    (StudyView::Strain, "Déformation"),
    (StudyView::Inside, "Intérieur"),
];

/// Réglages en cours d'édition ; validés au relâchement de la souris.
#[derive(Default)]
pub struct BodySection {
    pending: Option<(EntityId, Flesh, f32)>,
}

impl Viewer<'_> {
    pub(super) fn body_ui(&mut self, ui: &mut Ui, id: EntityId, entity: Entity) {
        let world = &self.state.engine.world;
        let human = world.get::<Model3d>(entity).is_some_and(|m| {
            let assets = world.get_resource::<AnimAssets>();
            let skeleton = assets.and_then(|a| a.skeleton(&m.model).ok());
            skeleton.is_some_and(|s| s.body.is_some())
        });
        if !human {
            return;
        }
        let flesh = world.get::<Flesh>(entity).copied().unwrap_or_default();
        let ragdoll = world.get::<ActiveRagdoll>(entity).cloned();
        let tone = ragdoll.as_ref().map_or(1.0, |r| r.strength);
        let study = world.get::<BodyStudy>(entity).map(|s| s.view);
        let report = (world.get_resource::<BodyGauges>())
            .and_then(|g| g.0.get(&entity))
            .map(|g| g.report.clone());

        theme::section(ui, "Corps");
        let pending = self.ui_state.body.pending;
        let waiting = pending.filter(|p| p.0 == id);
        let (mut next, mut strength) = waiting.map_or((flesh, tone), |p| (p.1, p.2));
        ui.add(Slider::new(&mut next.fat, 0.3..=2.5).text("corpulence"));
        ui.add(Slider::new(&mut next.firm, 0.3..=4.0).text("fermeté de la chair"));
        ui.add(Slider::new(&mut strength, 0.0..=2.0).text("tonus des muscles"));
        ui.checkbox(&mut next.shown, "La chair se déforme");
        let mut exact = next.calc == FleshCalc::Exact;
        let asked = ui.checkbox(&mut exact, "Calcul exact");
        if asked
            .on_hover_text("Coupe le petit réseau qui remplace une partie du calcul de la chair quand beaucoup de personnages bougent.")
            .changed()
        {
            next.calc = if exact {
                FleshCalc::Exact
            } else {
                FleshCalc::Auto
            };
        }
        if (next, strength) != (flesh, tone) && ui.input(|i| i.pointer.any_down()) {
            self.ui_state.body.pending = Some((id, next, strength));
        } else {
            self.ui_state.body.pending = None;
            if next != flesh {
                self.set_component_of(id, "Flesh", &next);
            }
            if strength != tone {
                let mut r = ragdoll.clone().unwrap_or_default();
                r.strength = strength;
                self.set_component_of(id, "ActiveRagdoll", &r);
            }
        }

        ui.horizontal_wrapped(|ui| {
            ui.label("Montrer");
            for (view, label) in VIEWS {
                let current = study.unwrap_or_default() == view;
                if ui.selectable_label(current, label).clicked() {
                    self.set_component_of(id, "BodyStudy", &BodyStudy { view });
                    if ragdoll.is_none() {
                        self.set_component_of(id, "ActiveRagdoll", &ActiveRagdoll::default());
                    }
                }
            }
        });
        let mut fall = None;
        ui.menu_button("Faire tomber", |ui| {
            for f in ReferenceFall::ALL {
                if ui.button(f.label()).clicked() {
                    fall = Some(f);
                }
            }
        });
        if let Some(fall) = fall {
            self.start_fall(id, entity, fall);
        }
        if let Some(r) = report {
            let now = r.limbs.iter().map(|l| l.deformation_mm).fold(0.0, f32::max);
            for (label, value, most) in [
                (
                    "Force au sol",
                    format!("{:.1} kN", r.ground_force * 1e-3),
                    format!("{:.1} kN", r.peak_ground_force * 1e-3),
                ),
                (
                    "Vitesse du bassin",
                    format!("{:.1} m/s", r.pelvis_speed),
                    format!("{:.1} m/s", r.peak_pelvis_speed),
                ),
                (
                    "Chair écrasée",
                    format!("{now:.0} mm"),
                    format!("{:.0} mm", r.peak_deformation()),
                ),
            ] {
                ui.horizontal(|ui| {
                    ui.label(label);
                    ui.label(RichText::new(value).strong());
                    ui.label(RichText::new(format!("au plus fort : {most}")).color(color::muted()));
                });
            }
        }
    }

    pub(super) fn set_component_of(
        &mut self,
        id: EntityId,
        name: &str,
        value: &impl serde::Serialize,
    ) {
        match serde_json::to_value(value) {
            Ok(value) => {
                self.state.execute(Command::SetComponent {
                    id,
                    name: name.to_owned(),
                    value,
                });
            }
            Err(e) => self.state.say(Severity::Error, e.to_string()),
        }
    }

    fn start_fall(&mut self, id: EntityId, entity: Entity, fall: ReferenceFall) {
        let world = &mut self.state.engine.world;
        let order = FallOrder {
            id: Some(id),
            model: "",
            cube: se_building::CUBE_MODEL,
            place: None,
            yaw: None,
            view: None,
            stride: stride_of(world, entity),
        };
        let commands = order.commands(&fall.scene(), world);
        let cube = (world.get_resource::<AnimAssets>())
            .map(|a| a.root().join(se_building::CUBE_MODEL))
            .filter(|path| !path.exists());
        match commands {
            Ok((_, mut commands)) => {
                if let Some(path) = cube {
                    let file = Command::WriteFile {
                        path: path.display().to_string(),
                        contents: Some(se_building::cube_glb()),
                    };
                    commands.insert(0, file);
                }
                self.state.execute(Command::Batch {
                    label: format!("chute : {}", fall.label()),
                    commands,
                });
                let text = format!("{} : appuyer sur Jouer", fall.label());
                self.state.say(Severity::Info, text);
            }
            Err(e) => self.state.say(Severity::Error, e),
        }
    }
}
