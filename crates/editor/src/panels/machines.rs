//! « Machine » dans l'inspecteur (phase 209) : poser une machine entière ou une pièce, la remplacer,
//! la régler, lire son rapport et ce qui la freine. Mêmes outils, donc mêmes règles et même
//! annulation, que pour une IA : `machine_create`, `machine_part`, `machine_set`, `machine_snap`.

use egui::Ui;
use se_command::EntityId;
use se_ecs::entity::Entity;
use se_ecs::{LinkKind, MachinePart, PartKind};
use se_machine::build::Loose;
use se_machine::recipes::PARTS;
use se_machine::{MachineReport, Machines, Plant};
use serde_json::{Value, json};

use super::Viewer;
use crate::state::{EditorState, Severity};
use crate::theme;

/// Machines du menu : libellé, phrase donnée à `machine_create`.
const WHOLE: [(&str, &str); 8] = [
    (
        "Moulin à eau et scie",
        "un moulin à eau qui fait tourner une scie",
    ),
    (
        "Moulin à eau et scie droite",
        "un moulin à eau et une scie droite à bielle",
    ),
    (
        "Moulin à vent et meule",
        "un moulin à vent qui fait tourner une meule",
    ),
    (
        "Moteur et treuil",
        "un moteur électrique qui tire un treuil",
    ),
    ("Grue", "une grue"),
    ("Vérin hydraulique", "un vérin hydraulique"),
    ("Horloge", "une horloge"),
    ("Engrenages 12, 36, 60", "un train d'engrenages"),
];

/// Commande d'une pièce : nom du champ, libellé, valeur, bornes.
fn control(part: &PartKind) -> Option<(&'static str, &'static str, f32, [f32; 2])> {
    Some(match *part {
        PartKind::Motor { on, .. } => ("on", "Marche", on, [-1.0, 1.0]),
        PartKind::Engine { throttle, .. } => ("throttle", "Gaz", throttle, [0.0, 1.0]),
        PartKind::Handle { turn, .. } => ("turn", "Bras", turn, [-1.0, 1.0]),
        PartKind::Brake { on, .. } => ("on", "Serrage", on, [0.0, 1.0]),
        PartKind::Valve { open, .. } => ("open", "Ouverture", open, [-1.0, 1.0]),
        PartKind::Tool { load, .. } => ("load", "Effort demandé", load, [0.0, 3.0]),
        _ => return None,
    })
}

/// Mesures qu'on change le plus souvent : nom du champ, libellé, pas du glisser, unité.
const SIZES: [(&str, &str, f64, &str); 15] = [
    ("teeth", "Dents", 0.2, ""),
    ("module", "Module", 0.0005, " m"),
    ("radius", "Rayon", 0.01, " m"),
    ("width", "Largeur", 0.01, " m"),
    ("watts", "Puissance", 10.0, " W"),
    ("rpm", "Régime", 5.0, " tr/min"),
    ("torque", "Couple", 1.0, " N·m"),
    ("bore", "Alésage", 0.001, " m"),
    ("stroke", "Course", 0.01, " m"),
    ("max_bar", "Pression limite", 1.0, " bar"),
    ("starts", "Filets", 0.05, ""),
    ("sun", "Dents du centre", 0.2, ""),
    ("ring", "Dents de la couronne", 0.2, ""),
    ("pitch", "Pas", 0.0005, " m"),
    ("length", "Longueur", 0.01, " m"),
];

/// Ces mesures sont des nombres entiers.
const WHOLE_NUMBERS: [&str; 4] = ["teeth", "starts", "sun", "ring"];

fn number(x: f64) -> String {
    let digits = match x.abs() {
        x if x >= 100.0 => 0,
        x if x >= 10.0 => 1,
        _ => 2,
    };
    format!("{x:.digits$}").replace('.', ",")
}

/// Rapport lisible : « 5 fois plus lent que la source ».
fn ratio(r: f64) -> String {
    let back = if r < 0.0 { ", en sens inverse" } else { "" };
    let r = r.abs();
    if (r - 1.0).abs() < 1e-3 {
        format!("Même vitesse que la source{back}")
    } else if r > 1.0 {
        format!("{} fois plus vite que la source{back}", number(r))
    } else {
        format!(
            "{} fois plus lent que la source{back}",
            number(1.0 / r.max(1e-9))
        )
    }
}

impl EditorState {
    fn machine_tool(&mut self, tool: &str, args: Value) -> Option<Value> {
        match self.run_tool(tool, args) {
            Ok(reply) => match reply.into_iter().next() {
                Some(se_mcp::ToolContent::Text(t)) => serde_json::from_str(&t).ok(),
                Some(se_mcp::ToolContent::Json(v)) => Some(v),
                _ => None,
            },
            Err(e) => {
                self.say(Severity::Error, e);
                None
            }
        }
    }

    /// La pièce `id` vient d'être posée à la souris : elle se cale contre ce qu'elle touche presque.
    pub fn snap_machine(&mut self, id: EntityId) {
        let world = &mut self.engine.world;
        let Some(entity) = se_ecs::find_entity(world, id) else {
            return;
        };
        if world.get::<MachinePart>(entity).is_none() {
            return;
        }
        let list = se_machine::pieces(world);
        let Some(own) = list.iter().find(|p| p.id == id) else {
            return;
        };
        let Some(at) = own.place else { return };
        let plant = Plant::build(list.clone(), &Loose::new());
        // Un engrenage libre va contre le plus proche : à portée, pas à l'autre bout de l'atelier.
        let mut near: Option<(f64, EntityId)> = None;
        for other in list.iter().filter(|p| p.id != id) {
            let Some(place) = other.place else { continue };
            // Seules les dents se rencontrent sans lien : le reste se relie dans l'inspecteur.
            let teeth = |p: &PartKind| {
                matches!(
                    p,
                    PartKind::Gear { .. } | PartKind::Worm { .. } | PartKind::Rack { .. }
                )
            };
            if !teeth(&own.spec.part)
                || !teeth(&other.spec.part)
                || own.spec.links.iter().any(|l| l.by != LinkKind::Shaft)
            {
                continue;
            }
            let toward = at.at - place.at;
            let Ok(put) =
                se_machine::snap::beside(&own.spec.part, (&other.spec.part, &place), None, toward)
            else {
                continue;
            };
            let off = put.at.distance(at.at);
            let reach = 0.4 * f64::from(own.spec.part.reach().min(other.spec.part.reach()));
            if off > 1e-4 && off < reach && near.is_none_or(|(best, _)| off < best) {
                near = Some((off, other.id));
            }
        }
        let alone = own.spec.links.is_empty()
            && !list.iter().any(|p| p.spec.links.iter().any(|l| l.to == id));
        if let Some((_, to)) = near.filter(|_| alone) {
            self.machine_tool("machine_snap", json!({ "id": id, "to": to }));
        } else if (plant.faults.iter()).any(|f| f.fix.is_some() && f.parts.contains(&id)) {
            self.machine_tool("machine_snap", json!({}));
        }
    }
}

impl Viewer<'_> {
    /// Entrées du menu « Autre » de la hiérarchie ; `true` si l'une est choisie.
    pub(super) fn machine_create_ui(&mut self, ui: &mut Ui) -> bool {
        let mut chosen = None;
        ui.menu_button("Machine", |ui| {
            for (label, what) in WHOLE {
                if ui.button(label).clicked() {
                    chosen = Some(("machine_create", json!({ "what": what })));
                }
            }
        });
        ui.menu_button("Pièce de machine", |ui| {
            egui::ScrollArea::vertical()
                .max_height(420.0)
                .show(ui, |ui| {
                    for (kind, label, _) in PARTS {
                        if ui.button(label).clicked() {
                            chosen = Some((
                                "machine_part",
                                json!({ "kind": kind, "position": [0.0, 1.0, 0.0] }),
                            ));
                        }
                    }
                });
        });
        let Some((tool, args)) = chosen else {
            return false;
        };
        if let Some(made) = self.state.machine_tool(tool, args) {
            let id = made.get("source").or_else(|| made.get("id"));
            if let Some(id) = id.and_then(Value::as_u64) {
                self.state.select([EntityId(id)]);
            }
        }
        true
    }

    pub(super) fn machine_ui(&mut self, ui: &mut Ui, id: EntityId, entity: Entity) {
        let world = &mut self.state.engine.world;
        let Some(spec) = world.get::<MachinePart>(entity).cloned() else {
            return;
        };
        // La machine mesurée si la partie tourne, sinon son montage.
        let live = world
            .get_resource::<Machines>()
            .and_then(|m| m.all().iter().find(|m| m.rank_of(id).is_some()))
            .map(se_machine::Machine::report);
        let measured = live.is_some();
        let plant = Plant::build(se_machine::pieces(world), &Loose::new());
        let report = live.or_else(|| {
            (plant.machines.iter())
                .find(|m| m.rank_of(id).is_some())
                .map(se_machine::Machine::report)
        });
        theme::section(ui, "Machine");
        ui.label(spec.part.label());
        if let Some(report) = &report {
            report_ui(ui, id, report, measured);
        }
        let mut call: Option<(&str, Value)> = None;
        for fault in plant.faults.iter().filter(|f| f.parts.contains(&id)) {
            ui.colored_label(theme::color::error(), &fault.text);
            if fault.fix.is_some() && ui.button("Caler les pièces").clicked() {
                call = Some(("machine_snap", json!({})));
            }
        }
        if let Some((field, label, mut value, [low, high])) = control(&spec.part) {
            ui.horizontal(|ui| {
                ui.label(label);
                let slider = ui.add(egui::Slider::new(&mut value, low..=high));
                if slider.drag_stopped() || (slider.changed() && !slider.dragged()) {
                    call = Some(("machine_set", json!({ "id": id, "size": { field: value } })));
                }
            });
        }
        if let Some(change) = size_ui(ui, &spec.part) {
            call = Some(("machine_set", json!({ "id": id, "size": change })));
        }
        if spec.broken && ui.button("Réparer la pièce").clicked() {
            call = Some(("machine_set", json!({ "id": id, "repair": true })));
        }
        ui.horizontal_wrapped(|ui| {
            ui.menu_button("Remplacer par…", |ui| {
                if let Some(kind) = kinds_ui(ui, Some(&spec.part)) {
                    call = Some(("machine_set", json!({ "id": id, "kind": kind })));
                }
            });
            ui.menu_button("Ajouter contre elle…", |ui| {
                if let Some(kind) = kinds_ui(ui, None) {
                    call = Some(("machine_part", json!({ "kind": kind, "to": id })));
                }
            });
        });
        if let Some((tool, args)) = call {
            let made = self.state.machine_tool(tool, args);
            if tool == "machine_part"
                && let Some(new) = made.and_then(|m| m["id"].as_u64())
            {
                self.state.select([EntityId(new)]);
            }
        }
    }
}

/// Famille d'une pièce : ce qui donne la force, ce qui travaille, ce qui transmet.
fn family(kind: &str) -> usize {
    match kind {
        "motor" | "engine" | "handle" | "water_wheel" | "windmill" | "spring" => 0,
        "saw" | "millstone" | "fan" | "generator" | "drum" => 1,
        _ => 2,
    }
}

/// Menu des pièces ; celles qui font le même travail que `like` viennent d'abord.
fn kinds_ui(ui: &mut Ui, like: Option<&PartKind>) -> Option<&'static str> {
    let like = like.map(|part| match part {
        PartKind::Motor { .. }
        | PartKind::Engine { .. }
        | PartKind::Handle { .. }
        | PartKind::WaterWheel { .. }
        | PartKind::Windmill { .. }
        | PartKind::Spring { .. } => 0,
        PartKind::Tool { .. } | PartKind::Drum { .. } => 1,
        _ => 2,
    });
    let mut chosen = None;
    egui::ScrollArea::vertical()
        .max_height(420.0)
        .show(ui, |ui| {
            for same in [true, false] {
                for (kind, label, _) in PARTS {
                    if same == like.is_none_or(|l| l == family(kind)) && ui.button(label).clicked()
                    {
                        chosen = Some(kind);
                        ui.close();
                    }
                }
            }
        });
    chosen
}

fn report_ui(ui: &mut Ui, id: EntityId, report: &MachineReport, measured: bool) {
    let Some(part) = report.parts.iter().find(|p| p.id == id) else {
        return;
    };
    if let Some(r) = part.ratio {
        ui.label(ratio(r));
    }
    if !measured {
        ui.label("Lancez le jeu pour mesurer.");
        return;
    }
    let mut line = Vec::new();
    if let Some(rpm) = part.rpm {
        line.push(format!("{} tr/min", number(rpm)));
        line.push(format!("{} N·m", number(part.effort)));
    } else if let Some([speed, _]) = part.sliding {
        line.push(format!("{} m/s", number(speed)));
        line.push(format!("{} N", number(part.effort)));
    }
    line.push(format!("{} W", number(part.watts)));
    ui.label(line.join(", "));
    if let Some([bar, celsius, _]) = part.oil {
        ui.label(format!(
            "Huile : {} bar, {} °C",
            number(bar),
            number(celsius)
        ));
    }
    ui.label(&report.why);
}

/// Mesures de la pièce ; renvoie celles qu'on vient de changer.
fn size_ui(ui: &mut Ui, part: &PartKind) -> Option<Value> {
    let spec = serde_json::to_value(part).ok()?;
    let own = spec.as_object()?.values().next()?.as_object()?;
    let mut change = None;
    egui::Grid::new("mesures-machine")
        .num_columns(2)
        .show(ui, |ui| {
            for (field, label, speed, unit) in SIZES {
                let Some(mut value) = own.get(field).and_then(Value::as_f64) else {
                    continue;
                };
                let whole = WHOLE_NUMBERS.contains(&field);
                ui.label(label);
                // La valeur part d'un coup, à la fin du geste ou de la saisie.
                let key = ui.scope_id().with(field);
                if let Some(kept) = ui.data(|d| d.get_temp::<f64>(key)) {
                    value = kept;
                }
                let mut drag = egui::DragValue::new(&mut value)
                    .speed(speed)
                    .range(0.0..=1e7)
                    .suffix(unit);
                if whole {
                    drag = drag.max_decimals(0);
                }
                let r = ui.add(drag);
                if r.dragged() || r.has_focus() {
                    ui.data_mut(|d| d.insert_temp(key, value));
                } else {
                    ui.data_mut(|d| d.remove::<f64>(key));
                }
                if r.drag_stopped()
                    || r.lost_focus()
                    || (r.changed() && !r.dragged() && !r.has_focus())
                {
                    let old = own.get(field).and_then(Value::as_f64).unwrap_or(0.0);
                    if (value - old).abs() > 1e-9 {
                        change = Some(if whole {
                            json!({ field: value.round() as u64 })
                        } else {
                            json!({ field: value })
                        });
                    }
                }
                ui.end_row();
            }
        });
    change
}

#[cfg(test)]
mod tests {
    use se_machine::recipes::{Recipe, part_of};

    #[test]
    fn every_menu_entry_builds_something() {
        for (label, what) in super::WHOLE {
            Recipe::parse(what).unwrap_or_else(|e| panic!("{label} : {e}"));
        }
        for (kind, label, _) in super::PARTS {
            part_of(kind, &serde_json::Map::new()).unwrap_or_else(|e| panic!("{label} : {e}"));
        }
    }

    #[test]
    fn a_ratio_reads_like_a_sentence() {
        assert_eq!(super::ratio(0.2), "5,00 fois plus lent que la source");
        assert_eq!(
            super::ratio(-3.0),
            "3,00 fois plus vite que la source, en sens inverse"
        );
        assert_eq!(super::ratio(1.0), "Même vitesse que la source");
    }
}
