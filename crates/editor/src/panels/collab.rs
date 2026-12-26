//! Fenêtre « Collaboration » (phase 58) : héberger ou rejoindre une session d'édition à
//! plusieurs, voir qui est là (humain ou IA, sélection, modifications). Mêmes fonctions
//! que les outils MCP `collab_host`, `collab_join`, `collab_status`, `collab_leave`.

use egui::{RichText, Ui};
use se_collab::PeerKind;

use crate::state::{EditorState, Severity};
use crate::theme::{self, color};

/// État de la fenêtre.
pub struct CollabWindow {
    /// Fenêtre ouverte.
    pub open: bool,
    name: String,
    port: String,
    lan: bool,
    address: String,
    token: String,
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
            theme::section(ui, "Héberger cette scène");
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
            theme::section(ui, "Rejoindre une session");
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
