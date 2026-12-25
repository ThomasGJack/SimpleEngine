//! « Casse et corps mous » (phase 119) : créer, rendre cassable ou mou, frapper, réparer. Mêmes
//! commandes annulables que les outils MCP `destruction_object` et `soft_body`.

use egui::{RichText, Ui};
use se_command::EntityId;
use se_destruction::lab::{BenchRequest, TestBench, Trial, bench_command};
use se_destruction::{
    Breakable, HitRequest, ObjectKind, ObjectRequest, Plan, Rubble, SoftBody, SoftRequest,
    describe_state, hit, object_command, soft_command,
};
use se_ecs::entity::Entity;
use se_physics::Collider3d;

use super::Viewer;
use crate::state::Severity;
use crate::theme::{self, color};

const KINDS: [(&str, ObjectKind); 6] = [
    ("Mur", ObjectKind::Wall),
    ("Vitre", ObjectKind::Pane),
    ("Plancher", ObjectKind::Floor),
    ("Caisse", ObjectKind::Crate),
    ("Vase", ObjectKind::Vase),
    ("Bloc de pierre", ObjectKind::Block),
];

const TRIALS: [(&str, Trial); 4] = [
    ("Traction", Trial::Tension),
    ("Compression", Trial::Compression),
    ("Flexion", Trial::Bending),
    ("Choc", Trial::Impact),
];

impl Viewer<'_> {
    /// Entrées du menu « Autre » de la hiérarchie ; `true` si l'une est choisie.
    pub(super) fn destruction_create_ui(&mut self, ui: &mut Ui) -> bool {
        let mut plan = None;
        ui.menu_button("Objet cassable", |ui| {
            for (label, kind) in KINDS {
                if ui.button(label).clicked() {
                    plan = Some(self.object_plan(ObjectRequest {
                        kind: Some(kind),
                        ..ObjectRequest::default()
                    }));
                }
            }
        });
        ui.menu_button("Machine d'essai", |ui| {
            for (label, trial) in TRIALS {
                if ui.button(label).clicked() {
                    plan = Some(self.bench_plan(&BenchRequest {
                        trial: Some(trial),
                        material: Some("pine".to_owned()),
                        run: Some(true),
                        ..BenchRequest::default()
                    }));
                }
            }
        });
        if ui.button("Objet mou").clicked() {
            plan = Some(self.soft_plan(SoftRequest {
                young: Some(0.05),
                ..SoftRequest::default()
            }));
        }
        let Some(plan) = plan else {
            return false;
        };
        // L'objet créé est choisi : ses réglages s'affichent aussitôt.
        let made = plan.as_ref().ok().map(|p| p.id);
        self.run_destruction(plan);
        if made.is_some_and(|id| se_command::entity_by_id(&mut self.state.engine.world, id).is_ok())
        {
            self.state.select(made);
        }
        true
    }

    fn object_plan(&mut self, request: ObjectRequest) -> Result<Plan, String> {
        let registry = self.state.engine.registry.clone();
        object_command(&mut self.state.engine.world, &registry, request)
    }

    fn soft_plan(&mut self, request: SoftRequest) -> Result<Plan, String> {
        let registry = self.state.engine.registry.clone();
        soft_command(&mut self.state.engine.world, &registry, request)
    }

    fn bench_plan(&mut self, request: &BenchRequest) -> Result<Plan, String> {
        let registry = self.state.engine.registry.clone();
        bench_command(&mut self.state.engine.world, &registry, request).map(|(plan, _)| plan)
    }

    /// Réglages d'une machine d'essai : matière, essai, relance et résultat. En haut de
    /// l'inspecteur : c'est pour eux qu'on la choisit.
    pub(super) fn bench_ui(&mut self, ui: &mut Ui, id: EntityId, entity: Entity) {
        let Some(bench) = self.state.engine.world.get::<TestBench>(entity).cloned() else {
            return;
        };
        theme::section(ui, "Machine d'essai");
        let mut request = None;
        let state = describe_state(&mut self.state.engine.world, Some(id));
        let line = &state["benches"][0];
        if let Some(text) = line["problem"].as_str() {
            ui.label(RichText::new(text).color(color::muted()));
        } else {
            let mpa = line["strength_mpa"].as_f64().unwrap_or(0.0);
            ui.label(match line["expected"]["gap"].as_f64() {
                Some(gap) => format!("Cède à {mpa:.1} MPa, à {gap:+.1} % de la valeur mesurée"),
                None => format!("Cède à {mpa:.1} MPa"),
            });
            if let Some(verdict) = line["verdict"].as_str() {
                ui.label(RichText::new(verdict).color(color::muted()));
            }
        }
        ui.horizontal(|ui| {
            for (label, trial) in TRIALS {
                if ui
                    .selectable_label(bench.test.trial == trial, label)
                    .clicked()
                {
                    request = Some(BenchRequest {
                        trial: Some(trial),
                        ..BenchRequest::default()
                    });
                }
            }
        });
        ui.horizontal(|ui| {
            for (label, material) in [
                ("Pin", "pine"),
                ("Béton", "concrete"),
                ("Verre", "glass"),
                ("Verre trempé", "glass_tempered"),
                ("Acier", "steel"),
            ] {
                if ui.button(label).clicked() {
                    request = Some(BenchRequest {
                        material: Some(material.to_owned()),
                        ..BenchRequest::default()
                    });
                }
            }
        });
        if ui.button("Relancer l'essai").clicked() {
            request = Some(BenchRequest::default());
        }
        if let Some(request) = request {
            let plan = self.bench_plan(&BenchRequest {
                id: Some(id),
                run: Some(true),
                ..request
            });
            self.run_destruction(plan);
        }
    }

    pub(super) fn destruction_ui(&mut self, ui: &mut Ui, id: EntityId, entity: Entity) {
        if self.state.engine.world.get::<TestBench>(entity).is_some() {
            return;
        }
        let world = &self.state.engine.world;
        let breakable = world.get::<Breakable>(entity).cloned();
        let soft = world.get::<SoftBody>(entity).cloned();
        let broken = world.get::<Rubble>(entity).is_some();
        let solid = world.get::<Collider3d>(entity).is_some();
        if breakable.is_none() && soft.is_none() && !broken && !solid {
            return;
        }
        theme::section(ui, "Casse et corps mous");
        let mut object = None;
        let mut mou = None;
        if broken {
            let state = describe_state(&mut self.state.engine.world, Some(id));
            let line = &state["broken"][0];
            ui.label(format!(
                "Brisé : {} morceaux en place, {} tombés, {} retirés",
                line["held"], line["loose"], line["removed"]
            ));
            if ui.button("Réparer").clicked() {
                object = Some(ObjectRequest {
                    repair: true,
                    ..ObjectRequest::default()
                });
            }
        } else if let Some(b) = &breakable {
            let state = describe_state(&mut self.state.engine.world, Some(id));
            let resistance = &state["breakable"][0]["resistance"];
            if let Some(text) = resistance["problem"].as_str() {
                ui.label(RichText::new(text).color(color::muted()));
            } else if let Some(kg) = resistance["load_at_center_kg"].as_f64() {
                ui.label(format!("Porte {kg:.0} kg au milieu"));
            }
            let mut strength = b.strength * 100.0;
            let mut pieces = b.pieces.unwrap_or(0);
            ui.horizontal(|ui| {
                let drag = egui::DragValue::new(&mut strength)
                    .range(0.0..=1000.0)
                    .suffix(" % de sa résistance réelle");
                if ui.add(drag).changed() {
                    object = Some(ObjectRequest {
                        strength: Some(strength / 100.0),
                        ..ObjectRequest::default()
                    });
                }
                let drag = egui::DragValue::new(&mut pieces)
                    .range(0..=1000)
                    .suffix(" morceaux (0 : selon le choc)");
                if ui.add(drag).changed() {
                    object = Some(ObjectRequest {
                        // Un seul morceau n'est pas une casse.
                        pieces: Some(if pieces == 1 { 2 } else { pieces }),
                        ..ObjectRequest::default()
                    });
                }
            });
            if ui.button("Frapper").clicked() {
                let blow = HitRequest {
                    id: Some(id),
                    speed: Some(20.0),
                    mass: Some(100.0),
                    ..HitRequest::default()
                };
                match hit(&mut self.state.engine.world, &blow) {
                    Ok(_) => self
                        .state
                        .say(Severity::Info, "coup de 100 kg à 20 m/s au prochain tick"),
                    Err(e) => self.state.say(Severity::Error, e),
                }
            }
        } else if let Some(s) = &soft {
            let mut young = s.young.unwrap_or(0.0);
            let drag = egui::DragValue::new(&mut young)
                .range(0.0..=1000.0)
                .speed(0.01)
                .suffix(" MPa de rigidité (0 : celle de la matière)");
            if ui.add(drag).changed() {
                mou = Some(SoftRequest {
                    young: Some(young),
                    ..SoftRequest::default()
                });
            }
            let mut pinned = s.pinned;
            if ui.checkbox(&mut pinned, "Dessous fixé").changed() {
                mou = Some(SoftRequest {
                    pinned: Some(pinned),
                    ..SoftRequest::default()
                });
            }
        } else {
            ui.horizontal(|ui| {
                if ui.button("Rendre cassable").clicked() {
                    object = Some(ObjectRequest::default());
                }
                if ui.button("Rendre mou").clicked() {
                    mou = Some(SoftRequest {
                        young: Some(0.05),
                        ..SoftRequest::default()
                    });
                }
            });
        }
        let plan = match (object, mou) {
            (Some(r), _) => Some(self.object_plan(ObjectRequest { id: Some(id), ..r })),
            (_, Some(r)) => Some(self.soft_plan(SoftRequest { id: Some(id), ..r })),
            _ => None,
        };
        if let Some(plan) = plan {
            self.run_destruction(plan);
        }
    }

    pub(super) fn run_destruction(&mut self, plan: Result<Plan, String>) {
        match plan {
            Ok(plan) => {
                self.state.execute(plan.command);
            }
            Err(e) => self.state.say(Severity::Error, e),
        }
    }
}
