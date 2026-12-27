//! Fenêtre « Bugs signalés » (phase 225) : lire un bug, le voir au bon endroit et dans la bonne
//! version, dire qui s'en occupe, en signaler un avec la vue ouverte.

use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use egui::{RichText, Ui};
use serde_json::{Value, json};

use super::team::{ago, note, person_of};
use crate::state::EditorState;
use crate::team_files::Work;
use crate::theme::{self, color};

/// Capture d'un bug, lue sur un autre fil.
type Picture = Receiver<Option<egui::ColorImage>>;

/// État de la fenêtre.
#[derive(Default)]
pub struct BugsWindow {
    /// Fenêtre ouverte.
    pub open: bool,
    /// Déjà affichée : ouvrir un projet refait toutes les fenêtres.
    seen: bool,
    picked: Option<u64>,
    done: bool,
    picture: Option<(u64, Option<egui::TextureHandle>)>,
    coming: Option<(u64, Picture)>,
    writing: bool,
    text: String,
    problem: Option<String>,
}

fn state_of(ui: &mut Ui, bug: &Value) {
    let (word, dot) = match bug["state"].as_str().unwrap_or_default() {
        "open" => ("À faire", color::warn()),
        "taken" => ("En cours", color::accent()),
        "fixed" => ("Corrigé", color::ok()),
        _ => ("Sans suite", color::muted()),
    };
    theme::pill(ui, word, dot);
}

impl BugsWindow {
    /// Affiche la fenêtre si elle est ouverte.
    pub fn show(&mut self, ctx: &egui::Context, state: &mut EditorState) {
        // Changer de version pour un bug ne referme pas la fenêtre.
        let again = !std::mem::replace(&mut self.seen, true) && state.team.bugs.showing;
        if std::mem::take(&mut state.team.bugs.open) || again {
            self.open = true;
            self.picked = state
                .team
                .bugs
                .shown
                .as_ref()
                .and_then(|b| b["id"].as_u64());
        }
        state.team.bugs.showing = self.open;
        if !self.open {
            return;
        }
        state.bugs_fresh();
        ctx.request_repaint_after(Duration::from_millis(250));
        let mut open = true;
        egui::Window::new("Bugs signalés")
            .open(&mut open)
            .collapsible(true)
            .resizable(false)
            .pivot(egui::Align2::RIGHT_TOP)
            .default_pos(ctx.content_rect().right_top() + egui::vec2(-24.0, 90.0))
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.set_width(420.0);
                self.ui(ui, state);
            });
        self.open = open;
        state.team.bugs.showing = open;
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut EditorState) {
        self.away_ui(ui, state);
        for e in [&self.problem, &state.team.bugs.error]
            .into_iter()
            .flatten()
        {
            ui.label(RichText::new(e).color(color::error()));
        }
        if let Some((Work::Bug, _)) = state.team.files.progress() {
            note(ui, "Préparation de la version du bug…");
        }
        let Some(board) = state.team.bugs.board.clone() else {
            if state.team.bugs.error.is_none() {
                ui.label("Lecture…");
            }
            return;
        };
        let bugs = board["bugs"].as_array().map_or(&[][..], Vec::as_slice);
        let picked = self.picked;
        if let Some(bug) = bugs.iter().find(|b| b["id"].as_u64() == picked) {
            self.bug_ui(ui, state, bug, board["can_manage"] == true);
        } else {
            self.list_ui(ui, bugs);
            self.report_ui(ui, state);
        }
    }

    /// La copie ouverte n'est pas le projet : toujours dit, avec le chemin du retour.
    fn away_ui(&mut self, ui: &mut Ui, state: &mut EditorState) {
        let Some(away) = state.team.bugs.away.clone() else {
            return;
        };
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(format!("Version {}, ouverte pour regarder", away.version))
                    .strong()
                    .color(color::warn()),
            );
            note(
                ui,
                "C'est une copie : ce que tu y changes ne part pas chez l'équipe. Reviens au \
                 projet pour corriger, la vue reste au même endroit.",
            );
            let changed = state.has_unsaved_changes();
            let button = if changed {
                ui.button("Revenir sans garder les changements")
            } else {
                ui.button("Revenir au projet")
            };
            if button.clicked() {
                self.problem = state.bug_back(changed).err();
            }
        });
        ui.add_space(6.0);
    }

    fn list_ui(&mut self, ui: &mut Ui, bugs: &[Value]) {
        ui.checkbox(&mut self.done, "Montrer aussi les bugs réglés");
        let done = self.done;
        let left = |b: &&Value| done || b["state"] == "open" || b["state"] == "taken";
        let shown: Vec<&Value> = bugs.iter().filter(left).collect();
        if shown.is_empty() {
            note(ui, "Aucun bug à faire.");
        }
        egui::ScrollArea::vertical()
            .id_salt("equipe_bugs")
            .max_height(360.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                for b in shown {
                    let n = b["id"].as_u64().unwrap_or(0);
                    let text = b["text"].as_str().unwrap_or_default();
                    let mut first: String =
                        text.lines().next().unwrap_or_default().chars().collect();
                    if first.chars().count() > 60 {
                        first = first.chars().take(59).chain(['…']).collect();
                    }
                    ui.horizontal(|ui| {
                        if ui.link(format!("{n}. {first}")).clicked() {
                            self.picked = Some(n);
                            self.problem = None;
                        }
                    });
                    ui.horizontal(|ui| {
                        state_of(ui, b);
                        let who = person_of(b["who"].as_str().unwrap_or("?"), b["ai"] == true);
                        let when = ago(b["time"].as_u64().unwrap_or(0));
                        note(ui, &format!("version {}, {who}, {when}", b["game"]));
                    });
                    ui.add_space(4.0);
                }
            });
        ui.separator();
    }

    fn bug_ui(&mut self, ui: &mut Ui, state: &mut EditorState, bug: &Value, manage: bool) {
        let n = bug["id"].as_u64().unwrap_or(0);
        let text = |k: &str| bug[k].as_str().unwrap_or_default().to_owned();
        if ui.button("Tous les bugs").clicked() {
            self.picked = None;
        }
        theme::section(ui, &format!("Bug {n}"));
        ui.horizontal(|ui| {
            state_of(ui, bug);
            note(ui, &text("owner"));
        });
        egui::ScrollArea::vertical()
            .id_salt(("equipe_bug", n))
            .max_height(140.0)
            .show(ui, |ui| ui.label(text("text")));
        self.picture_ui(ui, state, bug, n);
        let who = person_of(bug["who"].as_str().unwrap_or("?"), bug["ai"] == true);
        let from = if bug["member"] == true {
            ""
        } else {
            " (testeur)"
        };
        let when = ago(bug["time"].as_u64().unwrap_or(0));
        note(ui, &format!("Signalé par {who}{from}, {when}"));
        let mut facts = vec![format!("version {}", bug["game"])];
        for k in ["scene", "spot", "device"] {
            let v = text(k);
            if !v.is_empty() {
                facts.push(v);
            }
        }
        note(ui, &facts.join(", "));
        if !text("note").is_empty() {
            ui.label(RichText::new(text("note")).color(color::warn()));
        }
        let idle = state.team.files.progress().is_none();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(idle, egui::Button::new("Ouvrir le bug"))
                .on_hover_text("Montre l'endroit, dans la version où il a été vu")
                .clicked()
            {
                self.problem = state.bug_open(n, false, false, None).err();
            }
            if ui
                .add_enabled(idle, egui::Button::new("Voir dans l'état actuel"))
                .on_hover_text("Même endroit, dans le projet d'aujourd'hui")
                .clicked()
            {
                self.problem = state.bug_open(n, true, false, None).err();
            }
        });
        if manage {
            ui.horizontal(|ui| {
                let mut set = |ui: &mut Ui, label: &str, to: &str| {
                    if ui.button(label).clicked() {
                        state.bugs_ask(Some((n, json!({ "state": to }))));
                    }
                };
                match bug["state"].as_str().unwrap_or_default() {
                    "open" => {
                        set(ui, "Je m'en occupe", "taken");
                        set(ui, "Bug corrigé", "fixed");
                        set(ui, "Sans suite", "dropped");
                    }
                    "taken" => {
                        set(ui, "Bug corrigé", "fixed");
                        set(ui, "Sans suite", "dropped");
                    }
                    _ => set(ui, "Rouvrir", "open"),
                }
            });
        }
    }

    fn picture_ui(&mut self, ui: &mut Ui, state: &mut EditorState, bug: &Value, n: u64) {
        if bug["image"] != true {
            return;
        }
        if let Some((of, picture)) = &self.coming
            && let Ok(image) = picture.try_recv()
        {
            let load = |i| (ui.ctx()).load_texture("equipe_bug", i, egui::TextureOptions::LINEAR);
            self.picture = Some((*of, image.map(load)));
            self.coming = None;
        }
        match &self.picture {
            Some((of, Some(texture))) if *of == n => {
                ui.add(
                    egui::Image::new(texture)
                        .max_width(ui.available_width())
                        .max_height(240.0)
                        .corner_radius(6.0),
                );
            }
            Some((of, None)) if *of == n => note(ui, "Capture illisible."),
            _ => {
                note(ui, "Lecture de la capture…");
                if self.coming.is_none() {
                    let (send, receive) = channel();
                    match state.bug_picture(n, move |image| {
                        let _ = send.send(image);
                    }) {
                        Ok(()) => self.coming = Some((n, receive)),
                        Err(e) => self.problem = Some(e),
                    }
                }
            }
        }
    }

    fn report_ui(&mut self, ui: &mut Ui, state: &mut EditorState) {
        if let Some(n) = state.team.bugs.sent {
            ui.label(RichText::new(format!("Bug {n} envoyé.")).color(color::ok()));
        }
        if !self.writing {
            if ui
                .button("Signaler un bug")
                .on_hover_text("Avec une capture de la vue, l'endroit et la version")
                .clicked()
            {
                self.writing = true;
                state.team.bugs.sent = None;
            }
            return;
        }
        let label = ui.label("Que se passe-t-il ?").id;
        ui.add(
            egui::TextEdit::multiline(&mut self.text)
                .char_limit(2000)
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        )
        .labelled_by(label);
        note(
            ui,
            "La vue telle que tu la vois, l'endroit, la scène et la version partent avec.",
        );
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!state.team.bugs.busy(), egui::Button::new("Envoyer le bug"))
                .clicked()
            {
                let text = self.text.clone();
                self.problem = state.bug_report(&text, "", false, None).err();
                if self.problem.is_none() {
                    self.text.clear();
                    self.writing = false;
                }
            }
            if ui.button("Ne pas l'envoyer").clicked() {
                self.writing = false;
            }
        });
    }
}
