//! Panneau « Créatures » (phase 177) : une phrase ou un croquis devient une créature qui marche.
//!
//! On la voit apprendre, on lit son examen, on lui dit où aller et on la bouscule. Chaque bouton
//! passe par l'outil MCP du même nom : même logique, même journal IA, annulable.

use egui::{Pos2, RichText, Sense, Stroke, Ui, Vec2};
use se_command::{EntityId, entity_by_id};
use se_creature::CreatureBody;
use se_ecs::Transform3d;
use se_mcp::ToolContent;
use serde_json::{Value, json};

use super::Viewer;
use crate::state::{EditorState, PlayMode, Severity};
use crate::theme::{self, color};

/// Phrases proposées.
const EXAMPLES: [&str; 5] = [
    "une araignée à six pattes, lourde devant",
    "un chien à trois pattes",
    "une autruche",
    "un crabe rouge",
    "un gros dinosaure à longue queue",
];
/// Hauteur de la feuille de croquis (points).
const SHEET: f32 = 220.0;

/// État du panneau.
pub struct CreaturesPanel {
    /// Phrase qui décrit la créature.
    pub text: String,
    /// Traits du croquis, en points de la feuille.
    pub strokes: Vec<Vec<[f32; 2]>>,
    /// Hauteur du dos d'une créature dessinée (m).
    pub height: f32,
    /// Créature affichée.
    pub shown: Option<EntityId>,
    /// Durée des leçons demandées ici (min).
    pub minutes: f32,
    /// Dernière erreur, en clair.
    pub message: String,
    sketching: bool,
}

impl Default for CreaturesPanel {
    fn default() -> Self {
        Self {
            text: EXAMPLES[0].to_owned(),
            strokes: Vec::new(),
            height: 0.8,
            shown: None,
            minutes: 5.0,
            message: String::new(),
            sketching: false,
        }
    }
}

fn is_creature(state: &mut EditorState, id: EntityId) -> bool {
    let world = &mut state.engine.world;
    entity_by_id(world, id).is_ok_and(|e| world.get::<CreatureBody>(e).is_some())
}

impl CreaturesPanel {
    fn tool(&mut self, state: &mut EditorState, tool: &str, args: Value) -> Option<Value> {
        match state.run_tool(tool, args) {
            Ok(content) => {
                self.message.clear();
                content.into_iter().find_map(|c| match c {
                    ToolContent::Text(t) => serde_json::from_str(&t).ok(),
                    ToolContent::Json(v) => Some(v),
                    ToolContent::Png(_) => None,
                })
            }
            Err(e) => {
                state.say(Severity::Error, e.clone());
                self.message = e;
                None
            }
        }
    }

    /// Crée la créature de la phrase, ou celle du croquis s'il y en a un, près de `at`.
    pub fn build(&mut self, state: &mut EditorState, at: glam::Vec3) {
        let mut args = json!({ "text": self.text, "position": [at.x, at.y, at.z] });
        if self.sketching {
            args["drawing"] = json!(self.strokes);
            args["height"] = json!(self.height);
        }
        if let Some(made) = self.tool(state, "creature_create", args) {
            self.shown = made["id"].as_u64().map(EntityId);
            state.selected = self.shown;
        }
    }

    /// Suit la sélection : la créature choisie dans la scène s'ouvre ici.
    fn follow(&mut self, state: &mut EditorState) {
        if let Some(id) = state.selected
            && is_creature(state, id)
        {
            self.shown = Some(id);
        }
        if let Some(id) = self.shown
            && !is_creature(state, id)
        {
            self.shown = None;
        }
    }

    /// La feuille où l'on dessine à la souris.
    fn sheet(&mut self, ui: &mut Ui) {
        ui.label(
            RichText::new("De profil : un ovale pour le corps, un trait par patte, une tête, une queue. Chaque patte dessinée en vaut deux.")
                .color(color::muted()),
        );
        let size = Vec2::new(ui.available_width(), SHEET);
        let (rect, response) = ui.allocate_exact_size(size, Sense::drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 6.0, color::app_bg());
        if response.drag_started() {
            self.strokes.push(Vec::new());
        }
        if response.dragged()
            && let Some(p) = response.interact_pointer_pos()
            && let Some(stroke) = self.strokes.last_mut()
        {
            let p = rect.clamp(p) - rect.min;
            // Un point tous les trois pixels suffit.
            let far = stroke
                .last()
                .is_none_or(|q| (p.x - q[0]).hypot(p.y - q[1]) > 3.0);
            if far {
                stroke.push([p.x, p.y]);
            }
        }
        if response.drag_stopped() && self.strokes.last().is_some_and(|s| s.len() < 2) {
            self.strokes.pop();
        }
        for stroke in &self.strokes {
            let line: Vec<Pos2> = stroke
                .iter()
                .map(|[x, y]| rect.min + Vec2::new(*x, *y))
                .collect();
            painter.line(line, Stroke::new(3.0, color::accent()));
        }
        ui.horizontal(|ui| {
            let some = !self.strokes.is_empty();
            if ui
                .add_enabled(some, egui::Button::new("Effacer le dernier trait"))
                .clicked()
            {
                self.strokes.pop();
            }
            if ui
                .add_enabled(some, egui::Button::new("Tout effacer"))
                .clicked()
            {
                self.strokes.clear();
            }
        });
        ui.add(
            egui::Slider::new(&mut self.height, 0.1..=6.0)
                .logarithmic(true)
                .suffix(" m")
                .text("hauteur du dos"),
        );
    }
}

/// « 9 sur 10 », ou un tiret avant l'examen.
fn score(report: &Value, name: &str) -> String {
    match (report[name].as_u64(), report["tries"].as_u64()) {
        (Some(n), Some(tries)) => format!("{n} sur {tries}"),
        _ => "—".into(),
    }
}

impl Viewer<'_> {
    pub(super) fn creatures_ui(&mut self, ui: &mut Ui) {
        self.ui_state.creatures.follow(self.state);
        egui::ScrollArea::vertical()
            .id_salt("creatures-scroll")
            .show(ui, |ui| {
                self.creature_maker(ui);
                self.creature_life(ui);
            });
    }

    fn creature_maker(&mut self, ui: &mut Ui) {
        theme::section(ui, "Inventer une créature");
        let at = self.viewport.orbit.unwrap_or_default().target.as_vec3();
        let at = glam::Vec3::new(at.x, 0.0, at.z);
        let panel = &mut self.ui_state.creatures;
        let field = ui.add(
            egui::TextEdit::singleline(&mut panel.text)
                .hint_text("un cheval à huit pattes…")
                .desired_width(f32::INFINITY),
        );
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.checkbox(&mut panel.sketching, "La dessiner");
        if panel.sketching {
            panel.sheet(ui);
        }
        if theme::accent_button(ui, "Créer").clicked() || enter {
            panel.build(self.state, at);
        }
        if !panel.sketching {
            ui.label(RichText::new("ou essayer :").color(color::muted()));
            ui.horizontal_wrapped(|ui| {
                for example in EXAMPLES {
                    if ui.button(example).clicked() {
                        example.clone_into(&mut panel.text);
                        panel.build(self.state, at);
                    }
                }
            });
        }
        if !panel.message.is_empty() {
            ui.label(RichText::new(&panel.message).color(color::error()));
        }
    }

    fn creature_life(&mut self, ui: &mut Ui) {
        let panel = &mut self.ui_state.creatures;
        let Some(id) = panel.shown else {
            ui.label(
                RichText::new("Choisir une créature de la scène pour la voir vivre et apprendre.")
                    .color(color::muted()),
            );
            return;
        };
        let world = &mut self.state.engine.world;
        let state = match se_creature::state_json(world, &json!(id.0)) {
            Ok(state) => state,
            Err(e) => {
                ui.label(RichText::new(e).color(color::error()));
                return;
            }
        };
        let entity = entity_by_id(world, id).ok();
        let body = entity.and_then(|e| world.get::<CreatureBody>(e));
        let name = body.map_or_else(String::new, |b| b.plan.name.clone());
        theme::section(ui, &format!("{name} : {} pattes", state["legs"]));
        let number = |key: &str| state[key].as_f64().unwrap_or_default();
        ui.label(format!(
            "{}, {:.1} kg, {:.2} m/s, {:.0} m parcourus, {} chute(s)",
            state["stance"].as_str().unwrap_or_default(),
            number("mass"),
            number("speed"),
            number("walked"),
            state["falls"],
        ));
        if let Some(problem) = state["problem"].as_str() {
            ui.label(RichText::new(problem).color(color::error()));
        }

        theme::section(ui, "Leçon");
        let lesson = &state["lesson"];
        let step = lesson["step"].as_str().unwrap_or("aucune");
        let busy = !matches!(step, "aucune" | "finie" | "arrêtée" | "échec");
        match (lesson["elapsed_s"].as_f64(), lesson["allowed_s"].as_f64()) {
            (Some(elapsed), Some(allowed)) if busy => {
                let part = (elapsed / allowed.max(1.0)).clamp(0.0, 1.0);
                #[allow(clippy::cast_possible_truncation)]
                ui.add(egui::ProgressBar::new(part as f32).text(format!("{step}, {elapsed:.0} s")));
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(500));
            }
            _ => {
                ui.label(format!("Leçon : {step}"));
            }
        }
        if let Some(error) = lesson["error"].as_str() {
            ui.label(RichText::new(error).color(color::error()));
        }
        let report = &lesson["report"];
        if report.is_object() {
            egui::Grid::new("creature-examen")
                .num_columns(2)
                .show(ui, |ui| {
                    for (label, key) in [
                        ("20 m de bosses sans tomber", "crossed"),
                        ("Debout après un choc", "recovered"),
                        ("Attendre, tourner, s'arrêter", "strolls"),
                        ("Relevés réussis", "rises"),
                    ] {
                        ui.label(label);
                        ui.label(score(report, key));
                        ui.end_row();
                    }
                });
        }
        ui.horizontal(|ui| {
            if busy {
                if ui.button("Arrêter la leçon").clicked() {
                    panel.tool(
                        self.state,
                        "creature_train",
                        json!({ "id": id.0, "stop": true }),
                    );
                }
                return;
            }
            if ui
                .button("Entraîner")
                .on_hover_text("Elle s'exerce en arrière-plan et garde le meilleur.")
                .clicked()
            {
                let args = json!({ "id": id.0, "minutes": panel.minutes });
                panel.tool(self.state, "creature_train", args);
            }
            ui.add(
                egui::DragValue::new(&mut panel.minutes)
                    .range(0.5..=60.0)
                    .suffix(" min"),
            );
            if ui
                .button("Examiner")
                .on_hover_text("Dix parcours, dix chocs, dix relevés, sans rien changer.")
                .clicked()
            {
                panel.tool(
                    self.state,
                    "creature_train",
                    json!({ "id": id.0, "minutes": 0 }),
                );
            }
        });

        theme::section(ui, "Essayer");
        let world = &mut self.state.engine.world;
        let place = entity.and_then(|e| world.get::<Transform3d>(e)).copied();
        let far = self.viewport.orbit.unwrap_or_default().target;
        ui.horizontal_wrapped(|ui| {
            if let Some(place) = place
                && ui
                    .button("Tout droit")
                    .on_hover_text("Elle part devant elle, à son allure.")
                    .clicked()
            {
                let to = place.position().as_vec3() + place.quat() * glam::Vec3::NEG_Z * 20.0;
                let args = json!({ "id": id.0, "goal": [to.x, to.z] });
                panel.tool(self.state, "creature_order", args);
                self.state.play();
            }
            if ui
                .button("Venir ici")
                .on_hover_text("Là où regarde la caméra.")
                .clicked()
            {
                let args = json!({ "id": id.0, "goal": [far.x, far.z] });
                panel.tool(self.state, "creature_order", args);
                self.state.play();
            }
            if ui.button("S'arrêter").clicked() {
                panel.tool(self.state, "creature_order", json!({ "id": id.0 }));
            }
            let live = self.state.mode() == PlayMode::Playing;
            if ui
                .add_enabled(live, egui::Button::new("Bousculer"))
                .on_hover_text("Une bourrade de côté, à sa taille.")
                .on_disabled_hover_text("Lancer la partie d'abord.")
                .clicked()
            {
                panel.tool(self.state, "creature_push", json!({ "id": id.0 }));
            }
        });
    }
}
