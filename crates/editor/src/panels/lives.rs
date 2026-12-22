//! Onglet « Vies » du panneau Instinct (phase 163) : créer une ville vivante, suivre ses
//! habitants, lire la vie de l'un d'eux et déclencher un évènement.
//!
//! Chaque bouton appelle l'outil MCP correspondant (`lives_*`).

use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use se_command::EntityId;
use se_gameplay::{LifePlace, Resident};
use serde_json::{Value, json};

use crate::theme::color;

use super::Viewer;

/// Habitants affichés au plus dans la liste.
const SHOWN: usize = 60;

/// État de l'onglet.
pub struct LivesPanel {
    residents: u32,
    seed: u32,
    search: String,
    refreshed: Option<Instant>,
    overview: Value,
    facts: Value,
    people: Vec<(u64, String)>,
    status: Value,
    shown: Option<EntityId>,
    message: String,
}

impl Default for LivesPanel {
    fn default() -> Self {
        Self {
            residents: 40,
            seed: 1,
            search: String::new(),
            refreshed: None,
            overview: Value::Null,
            facts: Value::Null,
            people: Vec::new(),
            status: Value::Null,
            shown: None,
            message: String::new(),
        }
    }
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// « 8 h 05 ».
fn hour(v: &Value) -> String {
    let h = v.as_f64().unwrap_or(0.0);
    format!("{} h {:02}", h.floor(), ((h.fract()) * 60.0).floor())
}

/// Phrase courte pour un fait de la chronique.
fn fact_line(f: &Value) -> String {
    let who = text(&f["who_name"]);
    let victim = text(&f["victim_name"]);
    let what = text(&f["what"]);
    let kind = match text(&f["kind"]) {
        "theft" => "vol",
        "assault" => "agression",
        "murder" => "meurtre",
        "death" => "mort",
        "help" => "aide",
        "gift" => "cadeau",
        "fire" => "incendie",
        "outage" => "panne",
        _ => "autre",
    };
    let mut line = format!("Jour {}, {} : {kind}", f["day"], hour(&f["hour"]));
    for (label, value) in [
        ("par", who),
        ("concerne", victim),
        ("objet :", what),
        ("lieu :", text(&f["place_name"])),
    ] {
        if !value.is_empty() {
            line.push_str(&format!(", {label} {value}"));
        }
    }
    line
}

impl Viewer<'_> {
    fn lives_tool(&mut self, tool: &str, args: Value, quiet: bool) -> Option<Value> {
        let r = if quiet {
            self.state.run_tool_quiet(tool, args)
        } else {
            self.ui_state.lives.refreshed = None;
            self.state.run_tool(tool, args)
        };
        match r {
            Ok(c) => {
                self.ui_state.lives.message.clear();
                Some(super::brain::json_of(&c)["result"].take())
            }
            Err(e) => {
                self.ui_state.lives.message = e;
                None
            }
        }
    }

    fn lives_refresh(&mut self) {
        let selected = self.state.selected;
        let l = &mut self.ui_state.lives;
        if l.shown == selected
            && l.refreshed
                .is_some_and(|r| r.elapsed() < Duration::from_secs(1))
        {
            return;
        }
        l.refreshed = Some(Instant::now());
        l.shown = selected;
        let search = l.search.trim().to_lowercase();
        let world = &mut self.state.engine.world;
        let mut q = world.query::<(&EntityId, &Resident, Option<&se_ecs::Name>)>();
        let mut people: Vec<(u64, String)> = q
            .iter(world)
            .map(|(id, r, n)| {
                let name = n.map_or("sans nom", |n| n.0.as_str());
                (id.0, format!("{name}, {}", r.job))
            })
            .filter(|(_, n)| search.is_empty() || n.to_lowercase().contains(&search))
            .collect();
        people.sort_unstable();
        people.truncate(SHOWN);
        let resident = selected
            .and_then(|id| se_gameplay::find_entity(world, id))
            .is_some_and(|e| world.get::<Resident>(e).is_some());
        self.ui_state.lives.people = people;
        self.ui_state.lives.overview = self
            .lives_tool("lives_overview", json!({}), true)
            .unwrap_or_default();
        self.ui_state.lives.facts = self
            .lives_tool("lives_facts", json!({ "limit": 8 }), true)
            .unwrap_or_default();
        self.ui_state.lives.status = match selected {
            Some(id) if resident => self
                .lives_tool("lives_status", json!({ "entity": id.0 }), true)
                .unwrap_or_default(),
            _ => Value::Null,
        };
    }

    pub(super) fn lives_ui(&mut self, ui: &mut Ui) {
        self.lives_refresh();
        ui.horizontal_wrapped(|ui| {
            ui.label("Habitants");
            ui.add(egui::DragValue::new(&mut self.ui_state.lives.residents).range(1..=5000));
            ui.label("Graine");
            ui.add(egui::DragValue::new(&mut self.ui_state.lives.seed));
            if ui
                .button("Créer une ville")
                .on_hover_text("Maisons, commerces, école, familles : tout vit dès la lecture")
                .clicked()
            {
                let args = json!({
                    "residents": self.ui_state.lives.residents,
                    "seed": self.ui_state.lives.seed,
                });
                if self.lives_tool("lives_town", args, false).is_some() {
                    // Sans carte de navigation, les habitants traverseraient les murs.
                    if let Err(e) = self.state.run_tool("nav_build", json!({})) {
                        self.ui_state.lives.message = e;
                    }
                }
            }
        });
        let o = self.ui_state.lives.overview.clone();
        if o["residents"].as_u64().unwrap_or(0) == 0 {
            ui.label(
                RichText::new("Aucun habitant dans la scène : créez une ville, ou demandez à l'IA (lives_settle).")
                    .color(color::muted()),
            );
            self.lives_message(ui);
            return;
        }
        ui.label(format!(
            "{} : jour {}, {} ; {} habitants, {} sans toit",
            text(&o["town"]),
            o["day"],
            hour(&o["hour"]),
            o["residents"],
            o["homeless"]
        ));
        self.lives_events(ui, &o);
        ui.separator();
        self.lives_person(ui);
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Chercher");
            if ui
                .text_edit_singleline(&mut self.ui_state.lives.search)
                .changed()
            {
                self.ui_state.lives.refreshed = None;
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (id, label) in &self.ui_state.lives.people {
                let on = self.state.selected == Some(EntityId(*id));
                if ui.selectable_label(on, label).clicked() {
                    self.state.selected = Some(EntityId(*id));
                }
            }
        });
        ui.separator();
        ui.label(RichText::new("Chronique").strong());
        for f in self.ui_state.lives.facts["facts"]
            .as_array()
            .into_iter()
            .flatten()
        {
            ui.label(fact_line(f)).on_hover_text(format!(
                "Fait n° {}, connu de {} habitants",
                f["fact"], f["known_by"]
            ));
        }
        self.lives_message(ui);
    }

    /// Alertes en cours et boutons sur le lieu sélectionné.
    fn lives_events(&mut self, ui: &mut Ui, overview: &Value) {
        for a in overview["alerts"].as_array().into_iter().flatten() {
            ui.horizontal(|ui| {
                let name = if a["kind"] == "fire" {
                    "Incendie en cours"
                } else {
                    "Panne en cours"
                };
                ui.label(RichText::new(name).color(color::warn()));
                if ui.button("Terminer l'alerte").clicked() {
                    self.lives_tool("lives_end_alert", json!({ "alert": a["id"] }), false);
                }
            });
        }
        let Some(id) = self.state.selected else {
            return;
        };
        let world = &mut self.state.engine.world;
        let Some(place) = se_gameplay::find_entity(world, id)
            .and_then(|e| world.get::<LifePlace>(e))
            .map(|p| p.name.clone())
        else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Lieu : {place}"));
            if ui.button("Mettre le feu").clicked() {
                self.lives_tool(
                    "lives_alert",
                    json!({ "kind": "fire", "place": id.0 }),
                    false,
                );
            }
            if ui.button("Couper le courant").clicked() {
                self.lives_tool(
                    "lives_alert",
                    json!({ "kind": "outage", "place": id.0 }),
                    false,
                );
            }
            if ui.button("Réparer le lieu").clicked() {
                self.lives_tool("lives_repair", json!({ "place": id.0 }), false);
            }
        });
    }

    /// Vie de l'habitant sélectionné.
    fn lives_person(&mut self, ui: &mut Ui) {
        let s = &self.ui_state.lives.status;
        if s.is_null() {
            ui.label(
                RichText::new("Choisissez un habitant pour lire sa vie.").color(color::muted()),
            );
            return;
        }
        ui.label(RichText::new(text(&s["name"])).strong());
        ui.label(format!(
            "{}, {}{}",
            text(&s["job"]),
            text(&s["doing_text"]),
            if s["grieving"] == true {
                ", en deuil"
            } else {
                ""
            }
        ));
        for (label, key) in [
            ("Logement", "home"),
            ("Travail", "work"),
            ("Maison perdue", "lost_home"),
        ] {
            if s[key].is_object() {
                ui.label(format!("{label} : {}", text(&s[key]["name"])));
            }
        }
        let names = |key: &str, extra: &str| -> String {
            let list: Vec<String> = s[key]
                .as_array()
                .into_iter()
                .flatten()
                .map(|p| match p[extra].as_str() {
                    Some(t) => format!("{} ({t})", text(&p["name"])),
                    None => text(&p["name"]).to_owned(),
                })
                .collect();
            list.join(", ")
        };
        for (label, line) in [
            ("Famille", names("family", "tie")),
            ("Amis", names("friends", "")),
        ] {
            if !line.is_empty() {
                ui.label(format!("{label} : {line}"));
            }
        }
        for (label, key) in [
            ("Faim", "hunger"),
            ("Énergie", "energy"),
            ("Compagnie", "social"),
            ("Distraction", "fun"),
        ] {
            let v = s["needs"][key].as_f64().unwrap_or(0.0) as f32;
            ui.add(egui::ProgressBar::new(v / 100.0).text(format!("{label} {v:.0} %")));
        }
        let memories = s["memories"].as_array().cloned().unwrap_or_default();
        if !memories.is_empty() {
            ui.label(RichText::new("Souvenirs").strong());
            for m in &memories {
                ui.label(text(m));
            }
        }
    }

    fn lives_message(&self, ui: &mut Ui) {
        if !self.ui_state.lives.message.is_empty() {
            ui.label(RichText::new(&self.ui_state.lives.message).color(color::warn()));
        }
    }
}
