//! Panneau « Atelier » (phase 166) : l'assistant de création de véhicules.
//!
//! On part d'une phrase ou d'un exemple, le véhicule apparaît dans la scène ; on règle ses
//! pièces avec des curseurs, on l'essaie au banc (mesures et courbes) et on le conduit au
//! clavier. Chaque bouton passe par l'outil MCP du même nom : même logique, même journal IA,
//! annulable.

use egui::{RichText, Sense, Stroke, Ui, Vec2};
use se_command::{EntityId, entity_by_id};
use se_mcp::ToolContent;
use se_vehicle::controls::{
    BUTTON_CONFIG, BUTTON_ENGINE, BUTTON_HANDBRAKE, BUTTON_THROTTLE_DOWN, BUTTON_THROTTLE_UP,
    BUTTON_YAW_LEFT, BUTTON_YAW_RIGHT,
};
use se_vehicle::land::lay;
use se_vehicle::land::trailer::MAX_TRAILERS;
use se_vehicle::machine::bench::{Curve, Trial, trial};
use se_vehicle::naval::{Stability, stability, status_with};
use se_vehicle::workshop::edit::built_of;
use se_vehicle::workshop::{Design, EXAMPLES, Part, PartKind, TRAILERS};
use se_vehicle::{
    Built, Ground, VehicleControls, VehicleKind, VehicleParams, VehicleState, WorldGround,
};
use serde_json::{Value, json};

use super::Viewer;
use crate::orbit::Orbit;
use crate::state::{EditorState, PlayMode, Severity};
use crate::theme::{self, color};
use crate::viewport::Viewport;

/// Écart entre deux véhicules posés à la suite (m).
const SPACING: f32 = 6.0;

/// État du panneau.
pub struct WorkshopPanel {
    /// Phrase de l'assistant.
    pub text: String,
    /// Véhicule affiché.
    pub shown: Option<EntityId>,
    /// Son plan, modifié par les curseurs avant d'être envoyé.
    pub design: Option<Design>,
    /// Pièce ouverte.
    pub part: usize,
    /// Dernier passage au banc.
    pub trial: Option<Trial>,
    /// Comparaison aux essais réels.
    pub real: super::real_trials::RealTrials,
    /// Derniers essais de la vidéo de référence.
    pub reference: Option<super::wheels::ReferenceBench>,
    /// Mécanique de la voiture affichée.
    pub mechanics: super::mechanics::MechanicsPanel,
    /// Moteur demandé par une phrase, ou changé pièce par pièce.
    pub engine: super::engine_block::EnginePanel,
    /// Avertisseur du véhicule affiché.
    pub horn: super::horn::HornPanel,
    /// Dernier choc d'essai.
    pub crash: Option<super::crash::CrashBench>,
    /// Le clavier conduit le véhicule affiché.
    pub driving: bool,
    /// Dernière erreur, en clair.
    pub message: String,
    /// Dernière réponse du sonar.
    pub echo: Option<Value>,
    /// Stabilité du plan affiché.
    plan: Option<(Design, Stability)>,
    save_name: String,
    new_kind: PartKind,
    /// Curseur du bras tenu par la souris : sa valeur avant d'être envoyée.
    held: Option<(String, f32)>,
}

impl Default for WorkshopPanel {
    fn default() -> Self {
        Self {
            text: "une berline de 1 500 kg à traction".to_owned(),
            shown: None,
            design: None,
            part: 0,
            trial: None,
            real: super::real_trials::RealTrials::default(),
            reference: None,
            mechanics: super::mechanics::MechanicsPanel::default(),
            engine: super::engine_block::EnginePanel::default(),
            horn: super::horn::HornPanel::default(),
            crash: None,
            driving: false,
            message: String::new(),
            echo: None,
            plan: None,
            save_name: String::new(),
            new_kind: PartKind::Load,
            held: None,
        }
    }
}

fn vehicle(state: &mut EditorState, id: EntityId) -> Option<se_vehicle::Vehicle> {
    let world = &mut state.engine.world;
    let entity = entity_by_id(world, id).ok()?;
    world.get::<se_vehicle::Vehicle>(entity).cloned()
}

impl WorkshopPanel {
    /// Valeur du curseur `name` pendant qu'on le tient.
    fn held(&self, name: &str) -> Option<f32> {
        let (held, value) = self.held.as_ref()?;
        (held == name).then_some(*value)
    }

    pub(super) fn tool(
        &mut self,
        state: &mut EditorState,
        tool: &str,
        args: Value,
    ) -> Option<Value> {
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

    /// Suit la sélection : le véhicule choisi dans la scène s'ouvre ici.
    pub fn follow(&mut self, state: &mut EditorState) {
        if let Some(id) = state.selected
            && vehicle(state, id).is_some()
        {
            self.open(state, id);
        }
        let Some(id) = self.shown else {
            return;
        };
        match vehicle(state, id).map(|v| v.params) {
            Some(VehicleParams::Built(b)) => {
                if self.design.as_ref() != Some(&b.design) {
                    self.design = Some(b.design.clone());
                }
            }
            Some(_) => self.design = None,
            None => {
                self.shown = None;
                self.design = None;
                self.trial = None;
                self.driving = false;
            }
        }
    }

    fn open(&mut self, state: &mut EditorState, id: EntityId) {
        if self.shown == Some(id) {
            return;
        }
        *self = Self {
            text: std::mem::take(&mut self.text),
            shown: Some(id),
            save_name: vehicle(state, id).map_or_else(String::new, |v| v.type_name),
            ..Self::default()
        };
    }

    /// Construit ce que dit la phrase, ou l'exemple `example`, près de `at`.
    pub fn build(&mut self, state: &mut EditorState, example: Option<&str>, at: glam::Vec3) {
        let world = &mut state.engine.world;
        let taken: Vec<glam::Vec3> = world
            .query::<&VehicleState>()
            .iter(world)
            .map(|s| s.position)
            .collect();
        let mut at = at;
        while taken
            .iter()
            .any(|p| (p.x - at.x).abs() < SPACING && (p.z - at.z).abs() < SPACING)
        {
            at.x += SPACING;
        }
        let base = example.unwrap_or("vehicule");
        let free = |n: &str| {
            !state
                .assets_root
                .join(format!("vehicles/{n}.sevehicle"))
                .exists()
        };
        let mut name = base.to_owned();
        let mut n = 2;
        while !free(&name) {
            name = format!("{base}-{n}");
            n += 1;
        }
        let mut args = json!({ "name": name, "position": [at.x, at.y, at.z] });
        match example {
            Some(example) => args["example"] = json!(example),
            None => args["text"] = json!(self.text),
        }
        if let Some(made) = self.tool(state, "vehicle_design", args)
            && let Some(id) = made["id"].as_u64().map(EntityId)
        {
            state.selected = Some(id);
            self.open(state, id);
            self.follow(state);
        }
    }

    /// Change, ajoute (`kind` dans `set`) ou retire (`None`) une pièce.
    pub fn set_part(&mut self, state: &mut EditorState, part: &str, set: Option<Value>) {
        let Some(id) = self.shown else {
            return;
        };
        let args = match set {
            Some(set) => json!({ "id": id.0, "part": part, "set": set }),
            None => json!({ "id": id.0, "part": part, "remove": true }),
        };
        self.tool(state, "vehicle_part", args);
        self.trial = None;
        // Refusé : les curseurs reviennent à ce que le véhicule a vraiment.
        self.design = None;
        self.follow(state);
    }

    /// Passe le véhicule affiché au banc d'essai.
    pub fn bench(&mut self, state: &mut EditorState) {
        let built = self.shown.and_then(|id| vehicle(state, id));
        self.trial = built.and_then(|v| v.params.built().map(|b| trial(b, 0.0)));
    }

    /// Lance ou rend le volant du véhicule affiché.
    pub fn drive(&mut self, state: &mut EditorState, on: bool) {
        self.driving = on && self.shown.is_some();
        if self.driving {
            state.play();
        }
        self.steer(state, VehicleControls::default());
    }

    /// Commandes du clavier pendant la conduite.
    pub fn steer(&self, state: &mut EditorState, controls: VehicleControls) {
        let world = &mut state.engine.world;
        if let Some(entity) = self.shown.and_then(|id| entity_by_id(world, id).ok()) {
            world.entity_mut(entity).insert(controls);
        }
    }

    /// À chaque image : le clavier conduit, la caméra suit le véhicule.
    pub fn drive_frame(&mut self, ui: &Ui, state: &mut EditorState, viewport: &mut Viewport) {
        if self.driving && state.mode() != PlayMode::Playing {
            self.driving = false;
        }
        if !self.driving {
            viewport.chase = None;
            return;
        }
        let typing = ui.ctx().egui_wants_keyboard_input();
        let controls = ui.input(|i| {
            let axis = |plus, minus| i8::from(i.key_down(plus)) - i8::from(i.key_down(minus));
            let bit = |on: bool, bit: u8| if on { bit } else { 0 };
            VehicleControls {
                steer: axis(egui::Key::ArrowRight, egui::Key::ArrowLeft),
                throttle: axis(egui::Key::ArrowUp, egui::Key::ArrowDown),
                buttons: bit(i.key_down(egui::Key::Space), BUTTON_HANDBRAKE)
                    | bit(i.key_down(egui::Key::PageUp), BUTTON_THROTTLE_UP)
                    | bit(i.key_down(egui::Key::PageDown), BUTTON_THROTTLE_DOWN)
                    | bit(i.key_down(egui::Key::A), BUTTON_YAW_LEFT)
                    | bit(i.key_down(egui::Key::E), BUTTON_YAW_RIGHT)
                    | bit(i.key_down(egui::Key::C), BUTTON_CONFIG)
                    | bit(i.key_down(egui::Key::X), BUTTON_ENGINE),
                horn: i.key_down(egui::Key::H),
            }
        });
        self.steer(
            state,
            if typing {
                VehicleControls::default()
            } else {
                controls
            },
        );
        let world = &mut state.engine.world;
        let Some(entity) = self.shown.and_then(|id| entity_by_id(world, id).ok()) else {
            return;
        };
        let Some(s) = world.get::<VehicleState>(entity) else {
            return;
        };
        let length = world
            .get::<se_vehicle::Vehicle>(entity)
            .and_then(|v| v.params.built().map(|b| b.size.max_element()))
            .unwrap_or(4.0);
        let chase = Orbit {
            target: s.exact() + glam::DVec3::Y * f64::from(0.25 * length),
            yaw: s.yaw,
            pitch: 0.3,
            distance: 2.2 * length,
            ..Orbit::default()
        };
        viewport.chase = Some(chase);
        ui.ctx().request_repaint();
    }
}

/// Réglage terminé : curseur relâché, ou valeur tapée.
fn finished(r: &egui::Response) -> bool {
    r.drag_stopped() || (r.changed() && !r.dragged())
}

/// Curseurs de la tourelle, des segments du bras et de la charge.
fn arm_ui(
    ui: &mut Ui,
    panel: &mut WorkshopPanel,
    state: &mut EditorState,
    id: EntityId,
    b: &Built,
) {
    let Some(arm) = &b.land.arm else { return };
    let Some(pose) = entity_by_id(&mut state.engine.world, id)
        .ok()
        .and_then(|e| state.engine.world.get::<VehicleState>(e))
        .map(|s| s.land.arm)
    else {
        return;
    };
    theme::section(ui, "Bras hydraulique");
    let names = |kind: PartKind| {
        b.design
            .parts
            .iter()
            .filter(move |p| p.kind == kind)
            .map(|p| p.name.clone())
    };
    let mut rows: Vec<(String, f32, [f32; 2])> = Vec::new();
    if arm.turret.is_some() {
        let turn = [-std::f32::consts::PI, std::f32::consts::PI];
        rows.extend(
            names(PartKind::Turret)
                .take(1)
                .map(|n| (n, pose.slew, turn)),
        );
    }
    for ((name, link), angle) in names(PartKind::Arm).zip(&arm.links).zip(pose.links) {
        rows.push((name, angle, link.range));
    }
    let mut asked = None;
    for (name, angle, [low, high]) in rows {
        let mut degrees = panel.held(&name).unwrap_or_else(|| angle.to_degrees());
        let range = low.to_degrees()..=high.to_degrees();
        let r = ui.add(
            egui::Slider::new(&mut degrees, range)
                .suffix("°")
                .text(&name),
        );
        if r.changed() {
            panel.held = Some((name.clone(), degrees));
        }
        if finished(&r) {
            panel.held = None;
            asked = Some(json!({ "id": id.0, "angles": { name: degrees } }));
        }
    }
    let most = arm.lift_limit(&pose).clamp(1.0, 1e6);
    let mut load = panel.held("charge").unwrap_or(pose.payload);
    let slider = egui::Slider::new(&mut load, 0.0..=most.max(pose.payload));
    let r = ui.add(slider.suffix(" kg").text("charge"));
    if r.changed() {
        panel.held = Some(("charge".to_owned(), load));
    }
    if finished(&r) {
        panel.held = None;
        asked = Some(json!({ "id": id.0, "payload": load }));
    }
    ui.label(format!("Les vérins lèvent {most:.0} kg dans cette pose."));
    if let Some(args) = asked {
        panel.tool(state, "vehicle_arm", args);
    }
}

/// Courbe du banc, avec ses axes et ses extrêmes.
fn curve_ui(ui: &mut Ui, curve: &Curve) {
    ui.label(RichText::new(curve.name).strong());
    let width = ui.available_width().min(420.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 90.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, color::app_bg());
    let bounds = |axis: usize| {
        curve
            .points
            .iter()
            .map(|p| p[axis])
            .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)))
    };
    let ((x0, x1), (y0, y1)) = (bounds(0), bounds(1));
    let y0 = y0.min(0.0);
    let inner = rect.shrink(6.0);
    let place = |p: &[f32; 2]| {
        egui::pos2(
            inner.left() + (p[0] - x0) / (x1 - x0).max(1e-6) * inner.width(),
            inner.bottom() - (p[1] - y0) / (y1 - y0).max(1e-6) * inner.height(),
        )
    };
    let line: Vec<_> = curve.points.iter().map(place).collect();
    painter.add(egui::Shape::line(line, Stroke::new(1.8, color::accent())));
    if let Some(at) = response.hover_pos()
        && let Some(p) = curve.points.iter().min_by(|a, b| {
            let far = |p: &[f32; 2]| (place(p).x - at.x).abs();
            far(a).total_cmp(&far(b))
        })
    {
        painter.circle_filled(place(p), 3.0, color::accent());
        response.on_hover_text(format!(
            "{} : {:.2}\n{} : {:.2}",
            curve.x, p[0], curve.y, p[1]
        ));
    }
    ui.label(
        RichText::new(format!(
            "{} de {x0:.0} à {x1:.0} ; {} jusqu'à {y1:.1}",
            curve.x, curve.y
        ))
        .small()
        .color(color::muted()),
    );
}

/// Un curseur par grandeur ; renvoie ce qui a changé, une fois le curseur relâché.
fn part_ui(ui: &mut Ui, part: &mut Part) -> Option<Value> {
    let mut done = None;
    egui::Grid::new("atelier-place")
        .num_columns(4)
        .show(ui, |ui| {
            for (label, field, values, range, speed) in [
                ("Place", "position", &mut part.position, -50.0..=50.0, 0.01),
                ("Taille", "size", &mut part.size, 0.01..=60.0, 0.01),
            ] {
                ui.label(label);
                let mut moved = false;
                for (v, axis) in values.iter_mut().zip(["x ", "y ", "z "]) {
                    let drag = egui::DragValue::new(v)
                        .range(range.clone())
                        .speed(speed)
                        .max_decimals(2)
                        .prefix(axis)
                        .suffix(" m");
                    moved |= finished(&ui.add(drag));
                }
                if moved {
                    done = Some(json!({ field: *values }));
                }
                ui.end_row();
            }
        });
    for setting in part.kind.settings() {
        let mut value = part.get(setting.name);
        let (lo, hi) = setting.range;
        let slider = egui::Slider::new(&mut value, lo..=hi)
            .logarithmic(lo > 0.0 && hi / lo > 50.0)
            .text(setting.help);
        let r = ui.add(slider).on_hover_text(setting.name);
        if r.changed() {
            part.settings.insert(setting.name.to_owned(), value);
        }
        if finished(&r) {
            done = Some(json!({ setting.name: value }));
        }
    }
    done
}

impl Viewer<'_> {
    pub(super) fn workshop_ui(&mut self, ui: &mut Ui) {
        self.ui_state.workshop.follow(self.state);
        egui::ScrollArea::vertical()
            .id_salt("atelier-scroll")
            .show(ui, |ui| {
                self.workshop_assistant(ui);
                self.workshop_vehicle(ui);
            });
    }

    /// Une phrase ou un exemple : le véhicule est posé devant la caméra.
    fn workshop_assistant(&mut self, ui: &mut Ui) {
        theme::section(ui, "Construire un véhicule");
        let at = self.viewport.orbit.unwrap_or_default().target.as_vec3();
        let panel = &mut self.ui_state.workshop;
        let field = ui.add(
            egui::TextEdit::singleline(&mut panel.text)
                .hint_text("un bateau de 8 m avec 300 chevaux…")
                .desired_width(f32::INFINITY),
        );
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if ui.button("Construire").clicked() || enter {
            panel.build(self.state, None, at);
        }
        ui.label(RichText::new("ou partir d'un exemple :").color(color::muted()));
        ui.horizontal_wrapped(|ui| {
            for example in EXAMPLES {
                if ui
                    .button(shown_name(example.name))
                    .on_hover_text(example.help)
                    .clicked()
                {
                    panel.build(self.state, Some(example.name), at);
                }
            }
        });
        if ui
            .button("Poser une voie ferrée")
            .on_hover_text("Une boucle posée sur le terrain devant la caméra. Un train construit à côté s'y place.")
            .clicked()
        {
            let points = lay::oval(glam::Vec2::new(at.x, at.z), 0.0, 200.0);
            let points: Vec<_> = points.iter().map(|p| [p.x, p.y]).collect();
            panel.tool(self.state, "vehicle_rails", json!({ "points": points, "closed": true }));
        }
        let world = &mut self.state.engine.world;
        let tracks = world.query::<&se_vehicle::RailTrack>().iter(world).count();
        let near = glam::Vec2::new(at.x, at.z);
        if tracks > 0
            && ui
                .button("Poser une voie d'évitement")
                .on_hover_text("Le long de la voie la plus proche de la caméra, avec un aiguillage à chaque bout.")
                .clicked()
        {
            match se_vehicle::workshop::edit::nearest_track(&mut self.state.engine.world, near, false) {
                Some(id) => {
                    let args = json!({ "siding_of": id.0, "position": [at.x, at.z] });
                    panel.tool(self.state, "vehicle_rails", args);
                }
                None => panel.message = "Aucune voie ferrée dans la scène.".into(),
            }
        }
        if tracks > 1
            && ui
                .button("Changer l'aiguillage")
                .on_hover_text("Celui de la voie déviée la plus proche. En conduite, braquer à gauche ou à droite choisit aussi la voie.")
                .clicked()
        {
            match se_vehicle::workshop::edit::nearest_track(&mut self.state.engine.world, near, true) {
                Some(id) => {
                    panel.tool(self.state, "vehicle_switch", json!({ "id": id.0 }));
                }
                None => panel.message = "Aucun aiguillage : posez d'abord une voie d'évitement.".into(),
            }
        }
        if !panel.message.is_empty() {
            ui.label(RichText::new(&panel.message).color(color::error()));
        }
    }

    /// Le véhicule affiché : pièces, réglages, banc, conduite.
    fn workshop_vehicle(&mut self, ui: &mut Ui) {
        let state = &mut *self.state;
        let panel = &mut self.ui_state.workshop;
        let Some(id) = panel.shown else {
            ui.add_space(6.0);
            ui.label("Choisissez un véhicule de la scène, ou construisez-en un.");
            return;
        };
        if let Some(mut asked) = super::engine_block::engine_ui(ui, &mut panel.engine, state, id) {
            asked["id"] = json!(id.0);
            panel.tool(state, "vehicle_engine", asked);
        }
        if let Some(mut asked) = super::mechanics::mechanics_ui(ui, &mut panel.mechanics, state, id)
        {
            asked["id"] = json!(id.0);
            panel.tool(state, "vehicle_mechanics", asked);
        }
        if let Some(mut asked) = super::horn::horn_ui(ui, &mut panel.horn, state, id) {
            asked["id"] = json!(id.0);
            panel.tool(state, "horn_sound", asked);
        }
        super::wheels::wheels_ui(ui, &mut panel.reference, &mut panel.message, state, id);
        super::crash::crash_ui(ui, panel, state, id);
        let Some(mut design) = panel.design.clone() else {
            ui.label("Ancien véhicule, sans pièces.");
            if ui.button("Traduire en pièces").clicked() {
                panel.tool(state, "vehicle_convert", json!({ "id": id.0 }));
            }
            return;
        };
        let Some(built) = vehicle(state, id).and_then(|v| v.params.built().cloned()) else {
            return;
        };
        theme::section(ui, "Véhicule");
        ui.label(format!(
            "{} de {:.0} kg, {:.0} km/h en pointe. Centre de gravité à {:.2} m du sol.",
            family_name(built.family),
            built.masses.mass,
            built.top_speed() * 3.6,
            built.rest() + built.masses.center[1],
        ));
        for advice in &built.warnings {
            ui.label(RichText::new(advice).color(color::warn()));
        }
        ui.horizontal_wrapped(|ui| {
            let pressed = if panel.driving {
                ui.button("Rendre le volant")
            } else {
                ui.button("Conduire").on_hover_text("Flèches : diriger et accélérer. Espace : frein à main. Page haut et bas : monter, descendre, gaz. A et E : pivoter. C : volets, train ou parachute. X : moteur. H : klaxon.")
            };
            if pressed.clicked() {
                panel.drive(state, !panel.driving);
            }
            if ui.button("Essayer au banc").clicked() {
                panel.bench(state);
            }
            panel.real.button(ui, id, &built);
            if ui.button("Réparer tout").clicked() {
                panel.tool(state, "vehicle_repair", json!({ "id": id.0 }));
            }
        });
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut panel.save_name)
                    .hint_text("nom du modèle")
                    .desired_width(130.0),
            );
            if ui.button("Enregistrer le véhicule").clicked() {
                let args = json!({ "name": panel.save_name, "id": id.0, "confirm": true });
                panel.tool(state, "vehicle_design", args);
            }
        });
        if let Some(t) = &panel.trial {
            theme::section(ui, "Banc d'essai");
            for (line, check) in t.lines().iter().zip(&t.checks) {
                let c = if check.ok { color::ok() } else { color::warn() };
                ui.label(RichText::new(line).color(c));
            }
            for curve in &t.curves {
                curve_ui(ui, curve);
            }
        }

        panel.real.show(ui, id);

        naval_ui(ui, panel, state, id);
        if built.land.arm.is_some() {
            arm_ui(ui, panel, state, id, &built);
        }
        if !matches!(built.family, VehicleKind::Horse)
            && (built.land.train.is_some() || built.land.trailers.len() < MAX_TRAILERS)
        {
            theme::section(ui, "Remorques et wagons");
            let mut list: Vec<Value> = design.trailers.iter().map(|_| Value::Null).collect();
            let count: usize = design.trailers.iter().map(|t| usize::from(t.count)).sum();
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("{count} attelé(s). Ajouter :"));
                let on_rails = built.land.train.is_some();
                for (name, help) in TRAILERS {
                    let fits = matches!(*name, "wagon" | "voiture-voyageurs") == on_rails;
                    if fits && ui.button(shown_name(name)).on_hover_text(*help).clicked() {
                        list.push(json!(name));
                        panel.tool(
                            state,
                            "vehicle_trailers",
                            json!({ "id": id.0, "trailers": list }),
                        );
                    }
                }
                if count > 0 && ui.button("Dételer").clicked() {
                    panel.tool(
                        state,
                        "vehicle_trailers",
                        json!({ "id": id.0, "trailers": [] }),
                    );
                }
            });
        }

        theme::section(ui, "Pièces");
        let health = entity_by_id(&mut state.engine.world, id)
            .ok()
            .and_then(|e| state.engine.world.get::<VehicleState>(e))
            .map(|s| s.machine.health);
        panel.part = panel.part.min(design.parts.len().saturating_sub(1));
        let mut change: Option<(String, Option<Value>)> = None;
        for (i, part) in design.parts.iter_mut().enumerate() {
            // La pièce et son double symétrique partagent une ligne : la plus abîmée compte.
            let double = format!("{} (", part.name);
            let left = built
                .fitted
                .iter()
                .zip(health.unwrap_or([100; se_vehicle::MAX_PARTS]))
                .filter(|(f, _)| f.name == part.name || f.name.starts_with(&double))
                .map(|(_, h)| h)
                .min()
                .unwrap_or(100);
            let mut text = RichText::new(if left < 100 {
                format!("{}, {left} %", part.name)
            } else {
                part.name.clone()
            });
            if left < 50 {
                text = text.color(color::error());
            }
            let row = ui.selectable_label(panel.part == i, text);
            if row.on_hover_text(part.kind.label()).clicked() {
                panel.part = i;
            }
            if panel.part != i {
                continue;
            }
            ui.indent(("atelier-piece", i), |ui| {
                let name = part.name.clone();
                if let Some(set) = part_ui(ui, part) {
                    change = Some((name.clone(), Some(set)));
                }
                if ui.button("Retirer la pièce").clicked() {
                    change = Some((name, None));
                }
            });
        }
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("atelier-sorte")
                .selected_text(panel.new_kind.label())
                .show_ui(ui, |ui| {
                    for kind in PartKind::ALL {
                        ui.selectable_value(&mut panel.new_kind, kind, kind.label());
                    }
                });
            if ui.button("Ajouter la pièce").clicked() {
                let kind = panel.new_kind;
                let mut n = 1;
                let mut name = kind.label().to_lowercase();
                while design.parts.iter().any(|p| p.name == name) {
                    n += 1;
                    name = format!("{} {n}", kind.label().to_lowercase());
                }
                let set = json!({ "kind": kind.name(), "size": [0.5, 0.4, 0.5] });
                change = Some((name, Some(set)));
                panel.part = design.parts.len();
            }
        });
        // Les curseurs gardent leur valeur pendant qu'on les tient.
        panel.design = Some(design);
        if let Some((name, set)) = change {
            panel.set_part(state, &name, set);
        } else if !ui.ctx().egui_is_using_pointer() {
            panel.follow(state);
        }
    }
}

/// Flottaison, voies d'eau et sonar d'un bateau ou d'un sous-marin.
fn naval_ui(ui: &mut Ui, panel: &mut WorkshopPanel, state: &mut EditorState, id: EntityId) {
    let world = &mut state.engine.world;
    let Ok((built, s)) = built_of(world, id) else {
        return;
    };
    // La stabilité ne dépend que du plan : calculée une fois, pas à chaque image.
    if panel.plan.as_ref().is_none_or(|(d, _)| *d != built.design) {
        panel.plan = stability(&built).map(|p| (built.design.clone(), p));
    }
    let Some((_, plan)) = panel.plan else {
        return;
    };
    let level = WorldGround::new(world, None).water_level(s.position.x, s.position.z);
    let Some(n) = status_with(plan, &built, &s, level) else {
        return;
    };
    theme::section(ui, "Flottaison");
    let meters = |v: Option<f32>| v.map_or_else(|| "il coule".to_owned(), |v| format!("{v:.2} m"));
    ui.label(format!(
        "Tirant d'eau : {}. Bord au-dessus de l'eau : {}.",
        meters(plan.draft_m),
        meters(plan.freeboard_m)
    ));
    if let Some(angle) = plan.capsize_deg {
        let text = if angle < 180.0 {
            format!("Il se redresse jusqu'à {angle:.0}° de gîte.")
        } else {
            "Il se redresse toujours.".to_owned()
        };
        ui.label(text);
    }
    if let Some(limit) = plan.crush_depth_m {
        ui.label(format!(
            "Profondeur : {:.0} m. La coque cède à {limit:.0} m.",
            n.depth_m.unwrap_or(0.0).max(0.0)
        ));
        ui.label(format!(
            "Ballasts pleins à {:.0} %, air comprimé : {:.0} %.",
            n.ballast_percent, n.air_percent
        ));
    }
    for (i, c) in n.compartments.iter().enumerate() {
        ui.horizontal(|ui| {
            let text = format!("Compartiment {} : {:.0} % d'eau", i + 1, c.water_percent);
            let wet = c.water_percent > 1.0;
            ui.label(RichText::new(text).color(if wet { color::warn() } else { color::muted() }));
            let (label, hole) = if c.hole_cm2 > 0.0 {
                ("Boucher", 0)
            } else {
                ("Percer", 50)
            };
            if ui.small_button(label).clicked() {
                let args = json!({ "id": id.0, "compartment": i, "hole_cm2": hole });
                panel.tool(state, "vehicle_leak", args);
            }
        });
    }
    ui.horizontal(|ui| {
        if ui.button("Vider l'eau").clicked() {
            panel.tool(state, "vehicle_leak", json!({ "id": id.0, "repair": true }));
        }
        let sonar = panel
            .design
            .as_ref()
            .is_some_and(|d| d.parts.iter().any(|p| p.kind == PartKind::Sonar));
        if sonar && ui.button("Émettre au sonar").clicked() {
            panel.echo = panel.tool(state, "vehicle_sonar", json!({ "id": id.0 }));
        }
    });
    if let Some(echo) = &panel.echo {
        let contacts = echo["contacts"].as_array().map_or(&[][..], Vec::as_slice);
        ui.label(format!(
            "Sonar : {} écho(s), {:.0} m d'eau dessous.",
            contacts.len(),
            echo["below_m"].as_f64().unwrap_or(0.0)
        ));
        for c in contacts {
            let number = |k: &str| c[k].as_f64().unwrap_or(0.0);
            ui.label(format!(
                "{} : {:.0} m, à {:.0}°, {:.0} m de fond",
                c["name"].as_str().unwrap_or("inconnu"),
                number("range_m"),
                number("bearing_deg"),
                number("depth_m").max(0.0)
            ));
        }
    }
}

/// Nom d'exemple tel qu'on l'écrit ; les fichiers et les outils s'en tiennent à l'ASCII.
fn shown_name(example: &'static str) -> &'static str {
    match example {
        "helicoptere" => "hélicoptère",
        "velo" => "vélo",
        other => other,
    }
}

fn family_name(family: VehicleKind) -> &'static str {
    match family {
        VehicleKind::Car => "Voiture",
        VehicleKind::Moto => "Moto",
        VehicleKind::Boat => "Bateau",
        VehicleKind::Plane => "Avion",
        VehicleKind::Helicopter => "Hélicoptère",
        VehicleKind::Submarine => "Sous-marin",
        VehicleKind::Spaceship => "Vaisseau",
        VehicleKind::Train => "Train",
        VehicleKind::Aerostat => "Ballon ou parachute",
        VehicleKind::Horse => "Monture",
    }
}
