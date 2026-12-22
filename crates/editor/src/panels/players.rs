//! Fenêtre « Joueurs » (phase 164) : tableau de bord du jeu et fiches de plantage, avec
//! l'accord des joueurs. Mêmes données que les outils MCP `creator_dashboard` et
//! `creator_crashes`.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use egui::{RichText, Ui};
use se_creator::CreatorApi;
use serde_json::Value;

use crate::state::{EditorState, Severity};
use crate::theme::{self, color};

/// Jours lus et jours sans revenir, comme `creator_dashboard` par défaut.
const PERIOD: (u32, u32) = (30, 7);
/// Lignes montrées dans chaque tableau.
const ROWS: usize = 12;

/// Réponse du serveur : tableau de bord et fiches de plantage.
type Answer = Result<(Value, Value), String>;

/// État de la fenêtre.
#[derive(Default)]
pub struct PlayersWindow {
    /// Fenêtre ouverte.
    pub open: bool,
    /// Projet dont les chiffres sont affichés.
    shown: Option<std::path::PathBuf>,
    waiting: Option<Receiver<Answer>>,
    answer: Option<Answer>,
}

/// Lit le tableau de bord, après avoir marqué la fiche `fixed` s'il y en a une.
fn read(api: &CreatorApi, fixed: Option<(String, bool)>) -> Answer {
    let read = || {
        if let Some((id, fixed)) = fixed {
            api.set_fixed(&id, fixed)?;
        }
        Ok((api.dashboard(PERIOD.0, PERIOD.1)?, api.crashes()?))
    };
    read().map_err(|e: se_creator::CreatorError| e.to_string())
}

fn rows<'a>(value: &'a Value, name: &str) -> &'a [Value] {
    value[name].as_array().map_or(&[], Vec::as_slice)
}

fn number(value: &Value) -> f32 {
    value.as_f64().unwrap_or_default() as f32
}

impl PlayersWindow {
    /// Ouvre la fenêtre et demande les derniers chiffres.
    pub fn open(&mut self, state: &mut EditorState) {
        self.open = true;
        self.ask(state, None);
    }

    /// Demande les chiffres au serveur, sur un autre fil : l'éditeur ne l'attend jamais.
    fn ask(&mut self, state: &mut EditorState, fixed: Option<(String, bool)>) {
        let assets = state.assets_root.clone();
        self.shown = Some(assets.clone());
        self.waiting = None;
        let api = match se_mcp::creator_api(&mut state.engine.world, &assets) {
            Ok(api) => api,
            Err(e) => {
                self.answer = Some(Err(e));
                return;
            }
        };
        let (send, receive) = channel();
        let started = std::thread::Builder::new()
            .name("se_joueurs".into())
            .spawn(move || {
                let _ = send.send(read(&api, fixed));
            });
        match started {
            Ok(_) => self.waiting = Some(receive),
            Err(e) => self.answer = Some(Err(format!("fil « se_joueurs » : {e}"))),
        }
    }

    /// Dessine la fenêtre si elle est ouverte.
    pub fn show(&mut self, ctx: &egui::Context, state: &mut EditorState) {
        if !self.open {
            return;
        }
        if self.shown.as_ref() != Some(&state.assets_root) {
            // Un autre projet vient de s'ouvrir.
            self.answer = None;
            self.ask(state, None);
        }
        match self.waiting.as_ref().map(Receiver::try_recv) {
            Some(Ok(answer)) => {
                self.answer = Some(answer);
                self.waiting = None;
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.answer = Some(Err("lecture interrompue".to_owned()));
                self.waiting = None;
            }
            Some(Err(TryRecvError::Empty)) => {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            None => {}
        }
        let mut open = true;
        egui::Window::new("Joueurs et plantages")
            .open(&mut open)
            .collapsible(false)
            .pivot(egui::Align2::CENTER_TOP)
            .default_pos(ctx.content_rect().center_top() + egui::vec2(0.0, 120.0))
            .default_width(620.0)
            .show(ctx, |ui| self.ui(ui, state));
        self.open = open;
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut EditorState) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Seuls comptent les joueurs qui ont accepté ; données anonymes.")
                    .color(color::muted())
                    .small(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let idle = self.waiting.is_none();
                if ui
                    .add_enabled(idle, egui::Button::new("Relire les chiffres"))
                    .clicked()
                {
                    self.ask(state, None);
                }
            });
        });
        ui.add_space(6.0);
        let mut fixed = None;
        match &self.answer {
            None => {
                ui.label(RichText::new("Lecture…").color(color::muted()));
            }
            Some(Err(e)) => {
                ui.label(RichText::new(e).color(color::warn()));
                ui.add_space(6.0);
                if theme::accent_button(ui, "Démarrer un serveur d'essai")
                    .on_hover_text(
                        "Sur ce PC et joignable de lui seul : pour voir ses propres parties \
                         avant de choisir un hébergement",
                    )
                    .clicked()
                {
                    self.start_local(state);
                }
            }
            Some(Ok((board, crashes))) => {
                egui::ScrollArea::vertical()
                    .max_height(520.0)
                    .show(ui, |ui| {
                        board_ui(ui, board);
                        fixed = crashes_ui(ui, crashes);
                    });
            }
        }
        if fixed.is_some() {
            self.ask(state, fixed);
        }
    }

    fn start_local(&mut self, state: &mut EditorState) {
        let assets = state.assets_root.clone();
        match se_mcp::creator_local(&mut state.engine.world, &assets) {
            Ok(url) => {
                state.say(
                    Severity::Info,
                    format!("jeu relié au serveur d'essai {url}"),
                );
                self.answer = None;
                self.ask(state, None);
            }
            Err(e) => self.answer = Some(Err(e)),
        }
    }
}

fn figure(ui: &mut Ui, name: &str, value: &str) {
    ui.vertical(|ui| {
        ui.label(RichText::new(value).size(22.0).strong());
        ui.label(RichText::new(name).color(color::muted()).small());
    });
    ui.add_space(18.0);
}

fn head(ui: &mut Ui, names: &[&str]) {
    for name in names {
        ui.label(RichText::new(*name).color(color::muted()).small());
    }
    ui.end_row();
}

fn board_ui(ui: &mut Ui, board: &Value) {
    theme::section(ui, "30 derniers jours");
    ui.horizontal(|ui| {
        figure(ui, "joueurs", &board["players"].to_string());
        figure(ui, "parties", &board["sessions"].to_string());
        let minutes = number(&board["median_minutes"]);
        figure(ui, "minutes par partie (médiane)", &format!("{minutes:.0}"));
        figure(
            ui,
            "heures jouées",
            &format!("{:.0}", number(&board["hours"])),
        );
    });
    ui.add_space(8.0);
    theme::section(ui, "Niveaux, du plus abandonné au moins abandonné");
    let levels = rows(board, "levels");
    if levels.is_empty() {
        ui.label(
            RichText::new("Aucun niveau : les scripts les annoncent avec stats.level(\"nom\").")
                .color(color::muted()),
        );
    } else {
        egui::Grid::new("players_levels")
            .num_columns(4)
            .spacing([16.0, 4.0])
            .striped(true)
            .show(ui, |ui| {
                head(ui, &["Niveau", "Joueurs", "Fini par", "Abandonnent ici"]);
                for level in levels.iter().take(ROWS) {
                    ui.label(level["name"].as_str().unwrap_or("?"));
                    ui.label(level["players"].to_string());
                    ui.label(level["finished"].to_string());
                    let rate = number(&level["abandon_rate"]).clamp(0.0, 1.0);
                    let text = format!("{} ({:.0} %)", level["abandoned"], rate * 100.0);
                    ui.add(
                        egui::ProgressBar::new(rate)
                            .desired_width(180.0)
                            .fill(color::border())
                            .text(text),
                    );
                    ui.end_row();
                }
            });
    }
    let machines = rows(board, "machines");
    if !machines.is_empty() {
        ui.add_space(8.0);
        theme::section(ui, "Images par seconde par machine");
        egui::Grid::new("players_machines")
            .num_columns(4)
            .spacing([16.0, 4.0])
            .striped(true)
            .show(ui, |ui| {
                head(ui, &["Machine", "Joueurs", "Moyenne", "Pires moments"]);
                for machine in machines.iter().take(ROWS) {
                    ui.label(machine["machine"].as_str().unwrap_or("?"));
                    ui.label(machine["players"].to_string());
                    ui.label(format!("{:.0}", number(&machine["fps"])));
                    ui.label(format!("{:.0}", number(&machine["fps_low"])));
                    ui.end_row();
                }
            });
    }
    ui.add_space(8.0);
}

/// Fiches à corriger ; renvoie celle que le créateur vient de marquer.
fn crashes_ui(ui: &mut Ui, crashes: &Value) -> Option<(String, bool)> {
    theme::section(ui, "Plantages à corriger");
    let mut marked = None;
    let mut cards = rows(crashes, "crashes")
        .iter()
        .filter(|c| c["fixed"] != true)
        .peekable();
    if cards.peek().is_none() {
        ui.label(RichText::new("Aucun plantage reçu.").color(color::ok()));
    }
    for card in cards.take(ROWS) {
        let text = |name: &str| card[name].as_str().unwrap_or("?");
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{} ×", card["count"])).strong());
            ui.label(
                RichText::new(text("line"))
                    .monospace()
                    .color(color::error()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("Marquer corrigé")
                    .on_hover_text(
                        "La fiche se rouvre si le plantage revient dans une version plus récente",
                    )
                    .clicked()
                {
                    marked = Some((text("id").to_owned(), true));
                }
            });
        });
        ui.label(RichText::new(text("message")).color(color::muted()).small());
        ui.add_space(4.0);
    }
    marked
}
