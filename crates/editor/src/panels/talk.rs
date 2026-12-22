//! Onglet « Dialogue » du panneau Instinct (phase 68) : modèles de dialogue maison du
//! projet, affinage itératif (courbe d'apprentissage, note de chaque version), évaluation
//! et conversation de test avec un PNJ.
//!
//! Chaque bouton appelle l'outil MCP correspondant (`talk_train`, `talk_status`,
//! `talk_save`, `talk_eval`, `talk_test`).

use std::path::Path;
use std::time::{Duration, Instant};

use egui::{Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use se_brain::talk::ecs::TalkNpc;
use se_command::EntityId;
use serde_json::{Value, json};

use crate::theme::color;

use super::Viewer;

/// État de l'onglet.
#[derive(Default)]
pub struct TalkPanel {
    models: Vec<String>,
    refreshed: Option<Instant>,
    selected: Option<String>,
    status: Value,
    eval: Option<Value>,
    npc: Option<u64>,
    input: String,
    chat: Vec<(String, String)>,
    message: String,
}

fn list_models(root: &Path) -> Vec<String> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<String>, depth: u32) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() && depth < 6 {
                walk(&p, root, out, depth + 1);
            } else if p.extension().is_some_and(|x| x == "setalk")
                && let Ok(rel) = p.strip_prefix(root)
            {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out, 0);
    out.sort();
    out
}

/// Courbe de perte (accent) et notes des versions (points).
fn loss_curve(ui: &mut Ui, curve: &[Value], versions: &[Value]) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 110.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6.0, color::app_bg());
    let pts: Vec<(f32, f32)> = curve
        .iter()
        .filter_map(|p| Some((p["step"].as_f64()? as f32, p["loss"].as_f64()? as f32)))
        .collect();
    if pts.len() >= 2 {
        let max_x = pts.iter().map(|p| p.0).fold(1.0, f32::max);
        let max_y = pts.iter().map(|p| p.1).fold(0.1, f32::max);
        let to = |(x, y): (f32, f32)| {
            Pos2::new(
                rect.left() + 6.0 + (rect.width() - 12.0) * x / max_x,
                rect.bottom() - 6.0 - (rect.height() - 12.0) * y / max_y,
            )
        };
        let line: Vec<Pos2> = pts.iter().map(|&p| to(p)).collect();
        painter.add(egui::Shape::line(line, Stroke::new(1.5, color::accent())));
    }
    // Notes des versions, de gauche à droite, sur 1.
    let n = versions.len().max(1) as f32;
    for (i, v) in versions.iter().enumerate() {
        let s = v["score"].as_f64().unwrap_or(0.0) as f32;
        let c = Pos2::new(
            rect.left() + 10.0 + (rect.width() - 20.0) * (i as f32 + 0.5) / n,
            rect.bottom() - 6.0 - (rect.height() - 12.0) * s,
        );
        painter.circle_filled(c, 4.0, color::ok());
    }
    let _ = Rect::NOTHING;
}

impl Viewer<'_> {
    fn talk_tool(&mut self, tool: &str, args: Value, quiet: bool) -> Option<Value> {
        let r = if quiet {
            self.state.run_tool_quiet(tool, args)
        } else {
            self.state.run_tool(tool, args)
        };
        match r {
            Ok(c) => Some(super::brain::json_of(&c)),
            Err(e) => {
                self.ui_state.talk.message = e;
                None
            }
        }
    }

    pub(super) fn talk_ui(&mut self, ui: &mut Ui) {
        let root = self.state.assets_root.clone();
        let t = &mut self.ui_state.talk;
        if t.refreshed
            .is_none_or(|r| r.elapsed() > Duration::from_secs(2))
        {
            t.models = list_models(&root);
            t.refreshed = Some(Instant::now());
            if t.selected.is_some() {
                self.ui_state.talk.status = self
                    .talk_tool("talk_status", json!({}), true)
                    .unwrap_or(Value::Null);
                self.ui_state.talk.message.clear();
            }
        }
        if self.ui_state.talk.models.is_empty() {
            ui.label(
                RichText::new("Aucun modèle de dialogue (.setalk) : demandez à l'IA d'en affiner un depuis talk/base.setalk (talk_train).")
                    .color(color::muted()),
            );
            return;
        }
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            for m in &self.ui_state.talk.models {
                let on = self.ui_state.talk.selected.as_deref() == Some(m.as_str());
                if ui.selectable_label(on, m).clicked() {
                    pick = Some(m.clone());
                }
            }
        });
        if let Some(m) = pick {
            self.ui_state.talk.selected = Some(m);
            self.ui_state.talk.eval = None;
            self.ui_state.talk.refreshed = None;
        }
        let Some(rel) = self.ui_state.talk.selected.clone() else {
            return;
        };
        ui.separator();
        let job = self.ui_state.talk.status["jobs"]
            .as_array()
            .and_then(|j| j.iter().find(|x| x["model"] == rel.as_str()))
            .cloned();
        ui.horizontal(|ui| {
            if ui.button("Affiner (3 itérations)").clicked() {
                self.talk_tool("talk_train", json!({ "model": rel }), false);
                self.ui_state.talk.refreshed = None;
            }
            if ui.button("Arrêter l'affinage").clicked() {
                self.talk_tool("talk_status", json!({ "model": rel, "stop": true }), false);
            }
            if ui.button("Enregistrer la meilleure version").clicked() {
                self.talk_tool("talk_save", json!({ "model": rel, "confirm": true }), false);
                self.ui_state.talk.refreshed = None;
            }
            if ui.button("Évaluer").clicked() {
                self.ui_state.talk.eval =
                    self.talk_tool("talk_eval", json!({ "model": rel, "count": 40 }), false);
            }
        });
        if let Some(j) = &job {
            ui.label(format!(
                "{} — {}",
                j["state"].as_str().unwrap_or("?"),
                j["status"].as_str().unwrap_or("")
            ));
            let versions = j["versions"].as_array().cloned().unwrap_or_default();
            let notes: Vec<String> = versions
                .iter()
                .map(|v| {
                    format!(
                        "v{} : {:.2}",
                        v["version"],
                        v["score"].as_f64().unwrap_or(0.0)
                    )
                })
                .collect();
            ui.label(
                RichText::new(format!("Notes : {}", notes.join("  →  "))).color(color::muted()),
            );
            loss_curve(
                ui,
                j["curve"].as_array().map_or(&[], Vec::as_slice),
                &versions,
            );
            if j["state"] == "running" {
                ui.ctx().request_repaint_after(Duration::from_millis(700));
            }
        }
        if let Some(e) = &self.ui_state.talk.eval {
            ui.label(format!(
                "Note {:.2} — intentions {:.0} %, ancrage {:.0} %, sans contradiction {:.0} %",
                e["score"].as_f64().unwrap_or(0.0),
                e["intents"].as_f64().unwrap_or(0.0) * 100.0,
                e["grounded"].as_f64().unwrap_or(0.0) * 100.0,
                e["consistent"].as_f64().unwrap_or(0.0) * 100.0
            ));
        }
        // Conversation de test avec un PNJ qui porte ce modèle.
        ui.separator();
        let npcs: Vec<(u64, String)> = {
            let world = &mut self.state.engine.world;
            let mut q = world.query::<(&EntityId, &TalkNpc)>();
            q.iter(world)
                .filter(|(_, n)| n.model == rel)
                .map(|(id, n)| (id.0, n.persona.name.clone()))
                .collect()
        };
        if npcs.is_empty() {
            ui.label(
                RichText::new("Aucun PNJ de la scène n'utilise ce modèle (talk_set_persona).")
                    .color(color::muted()),
            );
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.label("Parler à :");
                // Une ville entière peut partager le modèle : les autres se choisissent dans « Vies ».
                for (id, name) in npcs.iter().take(40) {
                    let on = self.ui_state.talk.npc == Some(*id);
                    if ui.selectable_label(on, format!("{name} ({id})")).clicked() {
                        self.ui_state.talk.npc = Some(*id);
                        self.ui_state.talk.chat.clear();
                    }
                }
            });
            for (q, a) in &self.ui_state.talk.chat {
                ui.label(RichText::new(format!("Joueur : {q}")).color(color::muted()));
                ui.label(a);
            }
            let mut send = false;
            ui.horizontal(|ui| {
                let r = ui.text_edit_singleline(&mut self.ui_state.talk.input);
                send = ui.button("Envoyer").clicked()
                    || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            });
            if send
                && let Some(npc) = self.ui_state.talk.npc
                && !self.ui_state.talk.input.trim().is_empty()
            {
                let text = std::mem::take(&mut self.ui_state.talk.input);
                if let Some(a) =
                    self.talk_tool("talk_test", json!({ "npc": npc, "text": text }), false)
                {
                    let line = if a["source"] == "ecrit" {
                        format!("(dialogue écrit : {})", a["reason"].as_str().unwrap_or(""))
                    } else {
                        let intent = a["accepted"]["action"].as_str().unwrap_or("refusée");
                        format!(
                            "{}   [{intent}, {:.2} s]",
                            a["text"].as_str().unwrap_or(""),
                            a["first_sentence_s"].as_f64().unwrap_or(0.0)
                        )
                    };
                    self.ui_state.talk.chat.push((text, line));
                }
            }
        }
        if !self.ui_state.talk.message.is_empty() {
            ui.label(RichText::new(&self.ui_state.talk.message).color(color::warn()));
        }
    }
}
