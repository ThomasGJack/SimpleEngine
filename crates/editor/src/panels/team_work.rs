//! Fenêtre « Qui fait quoi » (phase 223) : qui est là et sur quoi, ce qui est réservé, et de quoi
//! réserver, libérer ou demander la place.

use std::time::Duration;

use egui::{RichText, Ui};
use serde_json::{Value, json};

use super::team::{ago, field, note, person, row};
use crate::state::EditorState;
use crate::team_live::shared_path;
use crate::theme::{self, color};

/// État de la fenêtre.
#[derive(Default)]
pub struct WorkWindow {
    /// Fenêtre ouverte.
    pub open: bool,
    /// Ce qu'on est en train de faire.
    mine: String,
    /// Fichier ou dossier à réserver.
    path: String,
    /// Réservation dont on demande la place, ou à qui l'on répond, et le message.
    talk: Option<(u64, String)>,
    problem: Option<String>,
}

/// « encore 12 min », d'après l'heure du serveur.
fn left(until: u64, now: u64) -> String {
    match until.saturating_sub(now) {
        0..=59 => "libre dans moins d'une minute".to_owned(),
        s => format!("libre dans {} min sans activité", s.div_ceil(60)),
    }
}

impl WorkWindow {
    /// Affiche la fenêtre si elle est ouverte.
    pub fn show(&mut self, ctx: &egui::Context, state: &mut EditorState) {
        // Ce que font les autres arrive du réseau : l'image doit suivre, fenêtre fermée ou non.
        if state.team.live.scene().is_some() {
            let alone = state.collab.as_ref().is_none_or(|c| c.peers().len() < 2);
            ctx.request_repaint_after(Duration::from_millis(if alone { 250 } else { 33 }));
        } else if state.team.live.board.is_some() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        if !self.open {
            return;
        }
        let mut open = true;
        egui::Window::new("Qui fait quoi")
            .open(&mut open)
            .collapsible(true)
            .resizable(false)
            .pivot(egui::Align2::RIGHT_TOP)
            .default_pos(ctx.content_rect().right_top() + egui::vec2(-16.0, 90.0))
            .default_width(400.0)
            .show(ctx, |ui| {
                ui.set_width(400.0);
                self.ui(ui, state);
            });
        self.open = open;
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut EditorState) {
        let Some(board) = state.team.live.board.clone() else {
            note(
                ui,
                "Rien à montrer : ouvre un projet partagé avec l'équipe (menu Fichier, Serveur \
                 d'équipe).",
            );
            return;
        };
        match state.team.live.scene().map(str::to_owned) {
            _ if !state.team.live.online() => note(
                ui,
                "Hors ligne : cette liste date de la dernière liaison. Tu continues, tout partira \
                 à son retour.",
            ),
            Some(scene) => {
                let saved = if state.team.live.all_saved() {
                    "enregistrée"
                } else {
                    "enregistrée toute seule de temps en temps, ou avec Ctrl+S"
                };
                note(ui, &format!("« {scene} » est modifiée en direct, {saved}."));
            }
            None => note(ui, "La scène ouverte n'est pas partagée en direct."),
        }
        let mut direct = state.team.live.enabled();
        if ui
            .checkbox(&mut direct, "Modifier la scène en direct avec l'équipe")
            .on_hover_text("Sinon, tes changements ne partent qu'une fois la scène enregistrée")
            .changed()
        {
            state.live_enable(direct);
        }
        ui.add_space(6.0);
        theme::section(ui, "Dans le projet");
        for p in board["people"].as_array().into_iter().flatten() {
            person_row(ui, state, p);
        }
        ui.add_space(6.0);
        theme::section(ui, "Réservé");
        let holds = board["holds"].as_array().map_or(&[][..], Vec::as_slice);
        if holds.is_empty() {
            note(ui, "Rien : chacun peut toucher à tout.");
        }
        let force = state.live_may_free();
        egui::ScrollArea::vertical()
            .id_salt("equipe_reservations")
            .max_height(240.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                for h in holds {
                    self.hold_row(ui, state, h, board["now"].as_u64().unwrap_or(0), force);
                }
            });
        ui.add_space(6.0);
        self.reserve_ui(ui, state);
        if let Some(e) = &self.problem {
            ui.label(RichText::new(e).color(color::error()));
        }
    }

    fn hold_row(&mut self, ui: &mut Ui, state: &mut EditorState, h: &Value, now: u64, force: bool) {
        let Some(id) = h["id"].as_u64() else { return };
        let mine = h["open_to_me"] == true;
        ui.push_id(id, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(h["what"].as_str().unwrap_or_default());
                let tint = if mine { color::accent() } else { color::warn() };
                ui.label(RichText::new(person(h)).small().color(tint));
            });
            if let Some(text) = h["note"].as_str().filter(|t| !t.is_empty()) {
                note(ui, &format!("« {text} »"));
            }
            note(
                ui,
                &format!(
                    "{}, {}",
                    ago(h["since"].as_u64().unwrap_or(0)),
                    left(h["until"].as_u64().unwrap_or(0), now)
                ),
            );
            let asks = h["asks"].as_array().map_or(&[][..], Vec::as_slice);
            for a in asks {
                let text = a["text"].as_str().unwrap_or_default();
                ui.label(
                    RichText::new(format!("{} demande la place. {text}", person(a)))
                        .small()
                        .color(color::warn()),
                );
            }
            if let Some(text) = h["answer"].as_str().filter(|t| !t.is_empty()) {
                note(ui, &format!("Réponse : {text}"));
            }
            let talking = self.talk.as_ref().is_some_and(|(n, _)| *n == id);
            ui.horizontal(|ui| {
                if mine {
                    if ui.button("Libérer").clicked() {
                        self.post(state, "work/free", json!({ "id": id }));
                    }
                    if !asks.is_empty() && !talking && ui.button("Répondre").clicked() {
                        self.talk = Some((id, String::new()));
                    }
                } else {
                    if !talking && ui.button("Demander la place").clicked() {
                        self.talk = Some((id, String::new()));
                    }
                    if force
                        && ui
                            .button("Libérer quand même")
                            .on_hover_text("Son travail déjà fait n'est pas perdu")
                            .clicked()
                    {
                        self.post(state, "work/free", json!({ "id": id }));
                    }
                }
            });
            if talking {
                self.talk_ui(ui, state, id, mine);
            }
            ui.add_space(4.0);
        });
    }

    fn talk_ui(&mut self, ui: &mut Ui, state: &mut EditorState, id: u64, mine: bool) {
        let Some((_, text)) = &mut self.talk else {
            return;
        };
        let hint = if mine {
            "Encore dix minutes"
        } else {
            "J'aimerais finir le port"
        };
        egui::Grid::new("equipe_message")
            .num_columns(2)
            .show(ui, |ui| row(ui, "Message", field(text, hint)));
        let body = json!({ "id": id, "text": text.trim() });
        ui.horizontal(|ui| {
            if ui.button("Envoyer le message").clicked() {
                let to = if mine { "work/answer" } else { "work/ask" };
                self.post(state, to, body);
                self.talk = None;
            }
            if ui.button("Ne rien envoyer").clicked() {
                self.talk = None;
            }
        });
        if !mine {
            note(
                ui,
                "Sans réponse ni travail de sa part pendant cinq minutes, la place se libère.",
            );
        }
    }

    fn reserve_ui(&mut self, ui: &mut Ui, state: &mut EditorState) {
        theme::section(ui, "Réserver");
        egui::Grid::new("equipe_reserver")
            .num_columns(2)
            .show(ui, |ui| {
                let hint = "Je refais le port";
                row(ui, "Ce que je fais", field(&mut self.mine, hint));
                let hint = "assets/scripts/ ou un fichier";
                row(ui, "Fichier ou dossier", field(&mut self.path, hint));
            });
        let scene = state.team.live.scene().map(str::to_owned);
        let object = state.selected.filter(|_| scene.is_some());
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    object.is_some(),
                    egui::Button::new("Réserver l'objet choisi"),
                )
                .on_disabled_hover_text("Choisis d'abord un objet de la scène partagée")
                .clicked()
                && let Some(id) = object
            {
                let target = json!({ "path": scene, "objects": [id.0] });
                self.reserve(state, target);
            }
            if ui
                .add_enabled(scene.is_some(), egui::Button::new("Réserver la scène"))
                .clicked()
            {
                self.reserve(state, json!({ "path": scene }));
            }
            let path = self.path.trim().to_owned();
            if ui
                .add_enabled(!path.is_empty(), egui::Button::new("Réserver ce fichier"))
                .clicked()
            {
                match state.live_path(&path) {
                    Ok(path) => self.reserve(state, json!({ "path": path })),
                    Err(e) => self.problem = Some(e),
                }
            }
            if ui
                .button("Dire ce que je fais")
                .on_hover_text("L'équipe et ses IA le voient dans cette liste, sans rien réserver")
                .clicked()
            {
                let text = self.mine.trim().to_owned();
                self.post(state, "work/note", json!({ "text": text }));
            }
        });
    }

    fn reserve(&mut self, state: &mut EditorState, target: Value) {
        let body = json!({ "target": target, "note": self.mine.trim() });
        self.post(state, "work/hold", body);
    }

    fn post(&mut self, state: &EditorState, path: &'static str, body: Value) {
        self.problem = state.team.live.post(path, body).err();
    }
}

fn person_row(ui: &mut Ui, state: &mut EditorState, p: &Value) {
    let online = p["online"] == true;
    ui.horizontal_wrapped(|ui| {
        let dot = if online { color::ok() } else { color::muted() };
        let name = person(p);
        let me = if p["mine"] == true && p["ai"] != true {
            " (toi)"
        } else {
            ""
        };
        theme::pill(ui, &format!("{name}{me}"), dot);
        if let Some(scene) = p["scene"].as_str() {
            let scene = scene.rsplit('/').next().unwrap_or(scene);
            let who = p["who"].as_str().unwrap_or_default();
            // Objet choisi par cette personne, dans la même scène que nous.
            let object = state
                .collab
                .as_ref()
                .filter(|c| c.is_room() && p["ai"] != true && p["mine"] != true)
                .and_then(|c| c.peers().iter().find(|q| q.name == who)?.selected);
            match object {
                Some(id) => {
                    let name = state
                        .name_of(id)
                        .unwrap_or_else(|| format!("objet n° {id}"));
                    note(ui, &format!("dans {scene}, sur « {name} »"));
                }
                None => note(ui, &format!("dans {scene}")),
            }
        } else if !online {
            note(ui, "pas là en ce moment");
        }
    });
    if let Some(text) = p["note"].as_str().filter(|t| !t.is_empty()) {
        let at = ago(p["note_at"].as_u64().unwrap_or(0));
        note(ui, &format!("     « {text} », {at}"));
    }
}

impl EditorState {
    /// Chemin partagé d'un fichier ou d'un dossier (finissant par `/`) du projet ouvert.
    pub(crate) fn live_path(&self, wanted: &str) -> Result<String, String> {
        let dir = self.team_dir()?;
        let folder = wanted.ends_with(['/', '\\']);
        let bare = wanted.trim_end_matches(['/', '\\']);
        let found = [&dir, &self.assets_root]
            .into_iter()
            .map(|root| root.join(bare))
            .find(|p| p.exists());
        let folder = folder || found.as_ref().is_some_and(|p| p.is_dir());
        // Un fichier à créer se réserve aussi.
        let path = shared_path(&dir, &found.unwrap_or_else(|| dir.join(bare)))
            .filter(|p| !p.is_empty())
            .ok_or_else(|| format!("« {wanted} » n'est pas dans le projet {}", dir.display()))?;
        Ok(if folder { path + "/" } else { path })
    }

    /// La personne a la permission de libérer la réservation d'un autre.
    fn live_may_free(&self) -> bool {
        let id = self
            .team_dir()
            .ok()
            .and_then(|d| self.team.files.known_project(&d));
        let view = self.team.view();
        view.and_then(|v| v["projects"].as_array())
            .into_iter()
            .flatten()
            .find(|p| p["id"].as_str() == id.as_deref())
            .and_then(|p| p["permissions"].as_array())
            .is_some_and(|l| l.iter().any(|x| x == "free_locks"))
    }
}
