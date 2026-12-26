//! Fenêtre « Serveurs de test » (phase 224) : lancer le jeu du projet partagé sur le serveur
//! d'équipe, le rejoindre, suivre son journal, l'arrêter.

use std::time::Duration;

use egui::{RichText, Ui};
use serde_json::{Value, json};

use super::team::{ago, note, person_of};
use crate::state::EditorState;
use crate::theme::{self, color};

/// État de la fenêtre.
#[derive(Default)]
pub struct TrialsWindow {
    /// Fenêtre ouverte.
    pub open: bool,
    /// Version nommée à lancer ; `None` : l'état actuel.
    version: Option<u64>,
    problem: Option<String>,
}

impl TrialsWindow {
    /// Affiche la fenêtre si elle est ouverte.
    pub fn show(&mut self, ctx: &egui::Context, state: &mut EditorState) {
        if !self.open {
            return;
        }
        state.trials_fresh();
        ctx.request_repaint_after(Duration::from_millis(250));
        let mut open = true;
        egui::Window::new("Serveurs de test")
            .open(&mut open)
            .collapsible(true)
            .resizable(false)
            .pivot(egui::Align2::CENTER_TOP)
            .default_pos(ctx.content_rect().center_top() + egui::vec2(0.0, 90.0))
            .default_width(480.0)
            .show(ctx, |ui| {
                ui.set_width(480.0);
                self.ui(ui, state);
            });
        self.open = open;
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut EditorState) {
        let board = state.team.trials.board.clone();
        let Some(board) = board else {
            match &state.team.trials.error {
                Some(e) => ui.label(RichText::new(e).color(color::error())),
                None => ui.label("Lecture…"),
            };
            return;
        };
        if board["can_manage"] == true {
            self.launch_ui(ui, state, &board);
        } else {
            note(
                ui,
                "Ton rôle permet de jouer, pas de lancer un serveur : demande-le à un chef de \
                 projet.",
            );
        }
        if let Some((work, _)) = state.team.files.progress() {
            note(
                ui,
                if work == crate::team_files::Work::Join {
                    "Préparation du jeu sur ce PC…"
                } else {
                    "Envoi des derniers changements…"
                },
            );
        }
        for e in [&self.problem, &state.team.trials.error]
            .into_iter()
            .flatten()
        {
            ui.label(RichText::new(e).color(color::error()));
        }
        ui.add_space(6.0);
        let servers = board["servers"].as_array().map_or(&[][..], Vec::as_slice);
        if servers.is_empty() {
            note(ui, "Aucun serveur de test en ce moment.");
        }
        egui::ScrollArea::vertical()
            .id_salt("equipe_essais")
            .max_height(420.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                for t in servers {
                    self.server_ui(ui, state, t, board["can_manage"] == true);
                }
            });
        note(
            ui,
            "Pour essayer à plusieurs, pas pour ouvrir le jeu au public. Le jeu tourne sur une \
             copie : le projet ne change pas.",
        );
    }

    fn launch_ui(&mut self, ui: &mut Ui, state: &mut EditorState, board: &Value) {
        if state.team.files.history.is_none() && !state.team.files.calling() {
            self.problem = state.team_ask(None).err();
        }
        let named: Vec<(u64, String)> = state
            .team
            .files
            .history
            .as_ref()
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|v| {
                let name = v["label"].as_str().filter(|l| !l.is_empty())?;
                Some((v["n"].as_u64()?, name.to_owned()))
            })
            .collect();
        let shown = |v: Option<u64>| {
            named
                .iter()
                .find(|(n, _)| Some(*n) == v)
                .map_or("État actuel du projet", |(_, name)| name)
                .to_owned()
        };
        ui.horizontal(|ui| {
            let label = ui.label("Version du jeu").id;
            egui::ComboBox::from_id_salt("equipe_essai_version")
                .selected_text(shown(self.version))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.version, None, shown(None));
                    for (n, name) in &named {
                        ui.selectable_value(&mut self.version, Some(*n), name);
                    }
                })
                .response
                .labelled_by(label);
            let ready = board["ready"] == true;
            let button = egui::Button::new("Déployer un serveur de test");
            if ui
                .add_enabled(ready && !state.team.trials.busy(), button)
                .on_hover_text(
                    "Lance le jeu sur le serveur d'équipe ; tes changements partent d'abord",
                )
                .on_disabled_hover_text(if ready {
                    "Une demande est déjà en route"
                } else {
                    "Le serveur de jeu n'est pas installé sur le serveur d'équipe"
                })
                .clicked()
            {
                self.problem = match self.version {
                    None => state.trial_launch(false, None).err(),
                    Some(n) => {
                        let what = json!({ "version": n });
                        state.trials_ask(Some(("POST", String::new(), what)));
                        None
                    }
                };
            }
        });
    }

    fn server_ui(&mut self, ui: &mut Ui, state: &mut EditorState, t: &Value, manage: bool) {
        let Some(n) = t["id"].as_u64() else { return };
        let number = |k: &str| t[k].as_u64().unwrap_or(0);
        let phase = t["phase"].as_str().unwrap_or_default();
        ui.push_id(n, |ui| {
            theme::section(ui, &format!("Serveur {n}"));
            ui.horizontal_wrapped(|ui| {
                let (word, dot) = match phase {
                    "open" => ("Ouvert", color::ok()),
                    "starting" => ("Démarre", color::warn()),
                    "stopping" => ("S'arrête", color::warn()),
                    _ => ("Arrêté", color::muted()),
                };
                theme::pill(ui, word, dot);
                let game = t["label"]
                    .as_str()
                    .map_or_else(|| format!("version {}", number("version")), str::to_owned);
                ui.label(game);
                if phase == "open" {
                    note(
                        ui,
                        &format!(
                            "{} sur {} joueurs, {} Mo sur {}",
                            number("players"),
                            number("places"),
                            number("memory_mb"),
                            number("memory_limit_mb")
                        ),
                    );
                }
            });
            let by = person_of(t["by"].as_str().unwrap_or_default(), t["ai"] == true);
            note(ui, &format!("Lancé par {by}, {}", ago(number("started"))));
            if let Some(why) = t["why"].as_str().filter(|w| !w.is_empty()) {
                ui.label(RichText::new(why).small().color(color::warn()));
            }
            let watched = state.team.trials.watch == Some(n);
            ui.horizontal(|ui| {
                let idle = state.team.files.progress().is_none();
                if phase == "open"
                    && ui
                        .add_enabled(idle, egui::Button::new("Rejoindre"))
                        .on_hover_text("Ouvre le jeu sur ce PC, dans la version du serveur")
                        .clicked()
                {
                    self.problem = state.trial_join(n, false, None).err();
                }
                if !manage {
                    return;
                }
                if phase == "open"
                    && ui
                        .button("Redémarrer")
                        .on_hover_text("Même version, même monde")
                        .clicked()
                {
                    state.trials_ask(Some(("POST", format!("/{n}/restart"), json!({}))));
                }
                if matches!(phase, "open" | "starting") && ui.button("Arrêter").clicked() {
                    state.trials_ask(Some(("DELETE", format!("/{n}"), json!({}))));
                }
                let word = if watched {
                    "Cacher le journal"
                } else {
                    "Journal"
                };
                if ui.button(word).clicked() {
                    state.team.trials.watch = (!watched).then_some(n);
                    state.team.trials.log.clear();
                    state.trials_ask(None);
                }
            });
            if watched {
                egui::ScrollArea::vertical()
                    .id_salt("equipe_essai_journal")
                    .max_height(160.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        for line in &state.team.trials.log {
                            ui.label(RichText::new(line).small().monospace());
                        }
                    });
            }
            ui.add_space(6.0);
        });
    }
}
