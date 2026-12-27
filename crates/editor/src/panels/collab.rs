//! Fenêtre « Collaboration » (phase 58) : héberger ou rejoindre une session d'édition à
//! plusieurs, voir qui est là (humain ou IA, sélection, modifications). Mêmes fonctions
//! que les outils MCP `collab_host`, `collab_join`, `collab_status`, `collab_leave`.

use egui::{RichText, Ui};
use se_collab::PeerKind;

use crate::invites::Shared;
use crate::state::{EditorState, Severity};
use crate::theme::{self, color};

/// Amis invités par les boutons, au plus.
const FRIENDS: u16 = 8;

/// État de la fenêtre.
pub struct CollabWindow {
    /// Fenêtre ouverte.
    pub open: bool,
    name: String,
    port: String,
    lan: bool,
    address: String,
    token: String,
    code: String,
}

impl Default for CollabWindow {
    fn default() -> Self {
        Self {
            open: false,
            name: std::env::var("USERNAME")
                .or_else(|_| std::env::var("USER"))
                .unwrap_or_else(|_| "Moi".to_owned()),
            port: crate::collab::DEFAULT_PORT.to_string(),
            lan: false,
            address: format!("127.0.0.1:{}", crate::collab::DEFAULT_PORT),
            token: String::new(),
            code: String::new(),
        }
    }
}

impl CollabWindow {
    /// Affiche la fenêtre si elle est ouverte.
    pub fn show(&mut self, ctx: &egui::Context, state: &mut EditorState) {
        if !self.open {
            return;
        }
        let mut open = true;
        egui::Window::new("Collaboration")
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .default_width(420.0)
            .show(ctx, |ui| self.ui(ui, state));
        self.open = open;
    }

    /// Code, amis et boutons de ce qui est ouvert avec un code (phase 215).
    fn invited(ui: &mut Ui, state: &mut EditorState, what: Shared, title: &str) {
        let status = state.invite_status(what);
        if status["open"] != true {
            return;
        }
        theme::section(ui, title);
        ui.horizontal(|ui| match status["code"].as_str() {
            Some(code) => {
                let code = format!("{} {}", &code[..code.len() / 2], &code[code.len() / 2..]);
                ui.label(RichText::new(&code).monospace().size(28.0).strong());
                if ui.button("Copier le lien").clicked() {
                    let link = status["link"].as_str().unwrap_or(&code).to_owned();
                    ui.ctx().copy_text(link);
                }
            }
            None => {
                ui.label("Aucun code : personne d'autre ne peut entrer.");
            }
        });
        if status["code"].is_string() && status["everywhere"] != true {
            ui.label(
                RichText::new("Sans internet : marche dans la même maison.")
                    .color(color::muted())
                    .small(),
            );
        }
        if let Some(problem) = status["problem"].as_str() {
            ui.label(RichText::new(problem).color(color::warn()));
        }
        for player in status["players"].as_array().into_iter().flatten() {
            let guest = player["guest"].as_u64().unwrap_or_default() as u32;
            let waits = player["waits"] == true;
            ui.horizontal(|ui| {
                ui.label(player["name"].as_str().unwrap_or("?"));
                let mut answer = None;
                if waits && ui.button("Accepter").clicked() {
                    answer = Some(true);
                }
                if ui
                    .button(if waits { "Refuser" } else { "Retirer" })
                    .clicked()
                {
                    answer = Some(false);
                }
                if let Some(accept) = answer
                    && let Err(e) = state.invite_answer(what, guest, accept)
                {
                    state.say(Severity::Error, e);
                }
            });
        }
        ui.horizontal(|ui| {
            if ui.button("Changer le code").clicked()
                && let Err(e) = state.invite_revoke(what, true)
            {
                state.say(Severity::Error, e);
            }
            if ui.button("Fermer l'invitation").clicked() {
                state.invite_close(what);
            }
        });
        ui.add_space(6.0);
    }

    /// Inviter, ou entrer avec un code.
    fn by_code(&mut self, ui: &mut Ui, state: &mut EditorState) {
        Self::invited(ui, state, Shared::Game, "Partie ouverte aux amis");
        Self::invited(ui, state, Shared::Editor, "Scène ouverte aux amis");
        theme::section(ui, "Avec un code");
        ui.horizontal(|ui| {
            for (what, label) in [
                (Shared::Editor, "Inviter à créer"),
                (Shared::Game, "Inviter à jouer"),
            ] {
                let open = state.invite_status(what)["open"] == true;
                let button = ui.add_enabled(!open, egui::Button::new(label));
                if button.clicked()
                    && let Err(e) = state.invite_open(what, FRIENDS, &self.name)
                {
                    state.say(Severity::Error, e);
                }
            }
        });
        if state.collab.is_none() {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.code)
                        .hint_text("Code d'un ami")
                        .desired_width(110.0),
                );
                for (what, label) in [(Shared::Editor, "Créer avec lui"), (Shared::Game, "Jouer")]
                {
                    let ready = !self.code.trim().is_empty() && !state.invites.is_joining();
                    if ui.add_enabled(ready, egui::Button::new(label)).clicked()
                        && let Err(e) =
                            state.invite_join(what, &self.code, &self.name, PeerKind::Human)
                    {
                        state.say(Severity::Error, e);
                    }
                }
            });
        }
        ui.add_space(6.0);
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut EditorState) {
        if !state.collab_status()["active"]
            .as_bool()
            .unwrap_or_default()
        {
            theme::section(ui, "Moi");
            ui.horizontal(|ui| {
                ui.label("Nom");
                ui.text_edit_singleline(&mut self.name);
            });
            ui.add_space(6.0);
        }
        self.by_code(ui, state);
        if state.collab.is_none() {
            theme::section(ui, "Par adresse : héberger cette scène");
            ui.horizontal(|ui| {
                ui.label("Port");
                ui.add(egui::TextEdit::singleline(&mut self.port).desired_width(70.0));
                ui.checkbox(&mut self.lan, "Réseau local");
                if ui.button("Héberger").clicked() {
                    let port = self
                        .port
                        .trim()
                        .parse()
                        .unwrap_or(crate::collab::DEFAULT_PORT);
                    if let Err(e) = state.collab_host(port, self.lan, &self.name) {
                        state.say(Severity::Error, e);
                    }
                }
            });
            ui.add_space(6.0);
            theme::section(ui, "Par adresse : rejoindre une session");
            egui::Grid::new("collab_join")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label("Adresse");
                    ui.text_edit_singleline(&mut self.address);
                    ui.end_row();
                    ui.label("Jeton");
                    ui.add(egui::TextEdit::singleline(&mut self.token).password(true));
                    ui.end_row();
                });
            if ui.button("Rejoindre").clicked() {
                let (a, t, n) = (self.address.clone(), self.token.clone(), self.name.clone());
                if let Err(e) = state.collab_join(&a, &t, &n, PeerKind::Human) {
                    state.say(Severity::Error, e);
                }
            }
            return;
        }
        let status = state.collab_status();
        let host = status["host"].as_bool().unwrap_or(false);
        theme::section(
            ui,
            if host {
                "Session hébergée"
            } else {
                "Session rejointe"
            },
        );
        ui.label(
            RichText::new(format!(
                "adresse : {}",
                status["address"].as_str().unwrap_or("?")
            ))
            .monospace(),
        );
        if let Some(token) = status["token"].as_str() {
            ui.label(RichText::new(format!("jeton : {token}")).monospace());
        }
        ui.add_space(6.0);
        theme::section(ui, "Présents");
        let me = status["me"].as_u64().unwrap_or(0);
        for p in status["peers"].as_array().into_iter().flatten() {
            let ai = p["kind"] == "ai";
            let id = p["id"].as_u64().unwrap_or(0);
            ui.horizontal(|ui| {
                let badge = if ai { "IA" } else { "humain" };
                ui.label(RichText::new(badge).small().color(if ai {
                    color::accent()
                } else {
                    color::ok()
                }));
                let mut name = p["name"].as_str().unwrap_or("?").to_owned();
                if id == me {
                    name.push_str(" (moi)");
                }
                if id == 0 {
                    name.push_str(" · hôte");
                }
                ui.label(name);
                let sel = p["selected"]
                    .as_u64()
                    .map_or_else(|| "—".to_owned(), |s| format!("#{s}"));
                ui.label(
                    RichText::new(format!(
                        "sélection {sel} · {} modif.",
                        p["edits"].as_u64().unwrap_or(0)
                    ))
                    .color(color::muted())
                    .small(),
                );
            });
        }
        ui.add_space(6.0);
        if ui.button("Quitter la session").clicked() {
            state.collab_leave();
        }
    }
}
