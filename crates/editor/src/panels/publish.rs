//! Fenêtre « Publier » (phase 214) : page du jeu proposée puis modifiable, vérification, « oui »
//! de la personne, lien à partager, versions. Les demandes préparées par une IA arrivent ici :
//! seul un clic dans cette fenêtre envoie le jeu.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use egui::{RichText, Ui};
use se_mcp::{export_page, page_dir, publish_desk};
use se_publish::{
    AGES, Desk, Issue, KeyLine, LOCAL_SERVICE, PageSheet, Plan, Published, State, Visibility,
};
use serde_json::json;

use crate::fx;
use crate::state::{EditorState, Severity};
use crate::theme::{self, color};

/// Côté du code à photographier (points).
const CODE_SIDE: f32 = 150.0;

/// Demande au service, faite sur un autre fil : l'éditeur ne l'attend jamais.
enum Order {
    Read,
    Version(u32),
    Remove,
}

/// Jeu tel que son service le connaît ; `None` : il n'y est plus.
type Answer = Result<Option<Published>, String>;

/// État de la fenêtre.
#[derive(Default)]
pub struct PublishWindow {
    /// Fenêtre ouverte.
    pub open: bool,
    /// Projet dont la page est affichée.
    project: Option<PathBuf>,
    sheet: Option<PageSheet>,
    /// Service choisi ; vide : essai sur ce PC.
    service: String,
    problem: Option<String>,
    /// Dernière demande déjà montrée : une nouvelle rouvre la fenêtre.
    shown: String,
    waiting: Option<Receiver<Answer>>,
    published: Option<Published>,
    /// Retrait à confirmer.
    removing: bool,
    /// Page affichée au lieu du dernier bilan.
    editing: bool,
}

fn note(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(color::muted()).small());
}

impl PublishWindow {
    /// Ouvre la page du jeu ouvert.
    pub fn open(&mut self, state: &mut EditorState) {
        self.open = true;
        self.editing = !matches!(
            publish_desk(&mut state.engine.world).state(),
            State::Checking | State::Waiting { .. } | State::Sending { .. }
        );
        self.load(state);
    }

    fn load(&mut self, state: &mut EditorState) {
        self.problem = None;
        self.published = None;
        self.waiting = None;
        self.removing = false;
        self.sheet = None;
        match state.project_file() {
            Ok(file) => {
                match PageSheet::open(&file) {
                    Ok(sheet) => {
                        let known = sheet.published.clone();
                        self.service = known
                            .as_ref()
                            .map(|p| p.service.clone())
                            .filter(|s| s != LOCAL_SERVICE)
                            .unwrap_or_default();
                        self.sheet = Some(sheet);
                        if known.is_some() {
                            self.ask(publish_desk(&mut state.engine.world), &file, Order::Read);
                        }
                    }
                    Err(e) => self.problem = Some(e.to_string()),
                }
                self.project = Some(file);
            }
            Err(e) => {
                self.problem = Some(e);
                self.project = None;
            }
        }
    }

    fn ask(&mut self, desk: Desk, project: &Path, order: Order) {
        let project = project.to_path_buf();
        let (send, receive) = channel();
        let work = move || {
            let run = || match order {
                Order::Read => desk.published(&project).map(|(_, game)| Some(game)),
                Order::Version(number) => {
                    let (service, game) = desk.published(&project)?;
                    service.roll_back(&game.game, number).map(Some)
                }
                Order::Remove => desk.unpublish(&project).map(|_| None),
            };
            let _ = send.send(run().map_err(|e: se_publish::PublishError| e.to_string()));
        };
        match std::thread::Builder::new()
            .name("se_publier".into())
            .spawn(work)
        {
            Ok(_) => self.waiting = Some(receive),
            Err(e) => self.problem = Some(format!("fil « se_publier » : {e}")),
        }
    }

    fn receive(&mut self, ctx: &egui::Context) {
        match self.waiting.as_ref().map(Receiver::try_recv) {
            Some(Ok(answer)) => {
                self.waiting = None;
                match answer {
                    Ok(Some(game)) => self.published = Some(game),
                    Ok(None) => {
                        self.published = None;
                        if let Some(sheet) = &mut self.sheet {
                            sheet.published = None;
                        }
                    }
                    Err(e) => self.problem = Some(e),
                }
            }
            Some(Err(TryRecvError::Disconnected)) => self.waiting = None,
            Some(Err(TryRecvError::Empty)) => {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            None => {}
        }
    }

    /// Dessine la fenêtre si elle est ouverte, et l'ouvre pour une demande qui attend un « oui ».
    pub fn show(&mut self, ctx: &egui::Context, state: &mut EditorState) {
        let desk = publish_desk(&mut state.engine.world);
        desk.ask_in_window();
        let step = desk.state();
        if let State::Waiting { plan } = &step
            && self.shown != plan.id
        {
            self.shown.clone_from(&plan.id);
            if !self.open {
                self.open(state);
            }
            self.editing = false;
        }
        if !self.open {
            return;
        }
        if state.project_file().ok() != self.project {
            self.load(state);
        }
        self.receive(ctx);
        if matches!(step, State::Checking | State::Sending { .. }) {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        let mut open = true;
        egui::Window::new("Publier")
            .open(&mut open)
            .collapsible(false)
            .pivot(egui::Align2::CENTER_TOP)
            .default_pos(ctx.content_rect().center_top() + egui::vec2(0.0, 70.0))
            .default_width(520.0)
            .default_height(620.0)
            .max_height((ctx.content_rect().height() - 110.0).max(240.0))
            .show(ctx, |ui| {
                let page = self.shows_page(&step);
                // Le bouton qui fait avancer reste visible sous la page, même longue.
                let actions = if page { 44.0 } else { 0.0 };
                egui::ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .max_height((ui.available_height() - actions).max(160.0))
                    .show(ui, |ui| self.ui(ui, state, &desk, step));
                if page && self.sheet.is_some() {
                    self.actions_ui(ui, state, &desk);
                }
            });
        self.open = open;
    }

    /// La page du jeu est affichée, plutôt que l'avancement ou le bilan d'une demande.
    fn shows_page(&self, step: &State) -> bool {
        match step {
            State::Checking | State::Sending { .. } => false,
            State::Waiting { .. } | State::Done { .. } | State::Failed { .. } => self.editing,
            _ => true,
        }
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut EditorState, desk: &Desk, step: State) {
        match step {
            State::Checking => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Le jeu est emballé puis lancé quelques secondes pour le vérifier…");
                });
            }
            State::Sending { plan } => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!("Envoi de « {} »…", plan.title));
                });
            }
            State::Waiting { plan } if !self.editing => self.answer_ui(ui, state, desk, &plan),
            State::Done { game } if !self.editing => {
                ui.label(
                    RichText::new("Le jeu est publié.")
                        .color(color::ok())
                        .strong(),
                );
                link_ui(ui, &game);
                ui.add_space(8.0);
                if ui.button("Retour à la page du jeu").clicked() {
                    self.published = Some(game);
                    self.reopen(state);
                }
            }
            State::Failed { reason } if !self.editing => {
                ui.label(RichText::new(reason).color(color::error()));
                if ui.button("Retour à la page du jeu").clicked() {
                    self.reopen(state);
                }
            }
            _ => self.page_ui(ui, state, desk),
        }
    }

    /// Relit la page : l'envoi y a noté où le jeu est publié.
    fn reopen(&mut self, state: &mut EditorState) {
        self.load(state);
        self.editing = true;
    }

    /// Vérification finie : ce qui part, et la question.
    fn answer_ui(&mut self, ui: &mut Ui, state: &mut EditorState, desk: &Desk, plan: &Plan) {
        if plan.check.ready() {
            ui.label(
                RichText::new("Le jeu démarre et peut partir.")
                    .color(color::ok())
                    .strong(),
            );
            ui.label(plan.summary());
        } else {
            ui.label(
                RichText::new("Le jeu ne peut pas encore partir.")
                    .color(color::error())
                    .strong(),
            );
        }
        ui.add_space(6.0);
        issues_ui(ui, &plan.check.issues);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if plan.check.ready() {
                if theme::accent_button(ui, "Oui, publier").clicked()
                    && let Err(e) = desk.confirm(&plan.id)
                {
                    self.problem = Some(e.to_string());
                }
                if ui.button("Pas maintenant").clicked() {
                    desk.cancel();
                    self.reopen(state);
                }
            } else {
                if theme::accent_button(ui, "Vérifier de nouveau").clicked() {
                    self.prepare(state, desk);
                }
                if ui.button("Retour à la page du jeu").clicked() {
                    desk.cancel();
                    self.reopen(state);
                }
            }
        });
    }

    /// Page du jeu, et le jeu déjà en ligne.
    fn page_ui(&mut self, ui: &mut Ui, state: &mut EditorState, desk: &Desk) {
        if let Some(problem) = &self.problem {
            ui.label(RichText::new(problem).color(color::warn()));
            ui.add_space(6.0);
        }
        if self.waiting.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                note(ui, "Lecture du jeu en ligne…");
            });
        }
        self.online_ui(ui, desk);
        let Some(sheet) = &mut self.sheet else {
            return;
        };
        theme::section(ui, "Page du jeu");
        let title = ui.label("Titre").id;
        ui.add(egui::TextEdit::singleline(&mut sheet.title).desired_width(f32::INFINITY))
            .labelled_by(title);
        let text = ui.label("Présentation").id;
        ui.add(
            egui::TextEdit::multiline(&mut sheet.description)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("Une ou deux phrases qui donnent envie de jouer"),
        )
        .labelled_by(text);
        ui.add_space(4.0);
        ui.label("Âge conseillé");
        let ages = AGES.map(|age| format!("{age}+"));
        let choices: Vec<_> = AGES
            .iter()
            .zip(&ages)
            .map(|(age, label)| (*age, None, label.as_str(), ""))
            .collect();
        if let Some(age) = fx::segments(ui, "publier_age", sheet.age, &choices) {
            sheet.age = age;
        }
        ui.add_space(4.0);
        ui.label("Qui peut y jouer");
        let choices = [
            (
                Visibility::Private,
                None,
                "Privé",
                Visibility::Private.label(),
            ),
            (
                Visibility::Unlisted,
                None,
                "À partager",
                Visibility::Unlisted.label(),
            ),
            (
                Visibility::Public,
                None,
                "Public",
                Visibility::Public.label(),
            ),
        ];
        if let Some(to) = fx::segments(ui, "publier_visibilite", sheet.visibility, &choices) {
            sheet.visibility = to;
        }
        note(ui, sheet.visibility.label());
        ui.add_space(4.0);
        ui.checkbox(&mut sheet.download, "Proposer aussi le jeu à télécharger");
        ui.add_space(4.0);
        keys_ui(ui, &mut sheet.keys);
        ui.add_space(4.0);
        let mut capture = false;
        ui.horizontal(|ui| {
            capture = ui
                .button("Prendre l'image du jeu")
                .on_hover_text("La vue de la caméra du jeu, dans la scène ouverte")
                .clicked();
            note(
                ui,
                if sheet.image.is_empty() {
                    "Aucune image : elle s'affiche avec le lien quand il est partagé"
                } else {
                    &sheet.image
                },
            );
        });
        ui.add_space(4.0);
        egui::CollapsingHeader::new("Où publier").show(ui, |ui| {
            let service = ui.label("Adresse du service").id;
            ui.add(
                egui::TextEdit::singleline(&mut self.service)
                    .hint_text("vide : essai sur ce PC")
                    .desired_width(320.0),
            )
            .labelled_by(service);
            note(
                ui,
                "L'essai sur ce PC donne un lien qui ne marche que depuis cet ordinateur.",
            );
        });
        if capture {
            self.capture(state);
        }
    }

    fn actions_ui(&mut self, ui: &mut Ui, state: &mut EditorState, desk: &Desk) {
        ui.separator();
        ui.horizontal(|ui| {
            if theme::accent_button(ui, "Vérifier le jeu")
                .on_hover_text("Rien ne part : la question vient après la vérification")
                .clicked()
            {
                self.prepare(state, desk);
            }
            let export = ui.button("Exporter la page").on_hover_text(
                "Un dossier à déposer chez n'importe quel hébergeur de pages, sans service ni \
                 compte",
            );
            if export.clicked() {
                self.export(state, desk);
            }
        });
    }

    fn online_ui(&mut self, ui: &mut Ui, desk: &Desk) {
        let Some(game) = self.published.clone() else {
            return;
        };
        theme::section(ui, "En ligne");
        link_ui(ui, &game);
        let mut order = None;
        for version in game.versions.iter().rev() {
            ui.horizontal(|ui| {
                ui.label(format!(
                    "Version {} ({})",
                    version.number, version.game_version
                ));
                note(ui, &se_publish::size_text(version.bytes));
                if version.number == game.live {
                    ui.label(RichText::new("en ligne").color(color::ok()).small());
                } else if ui
                    .small_button("Remettre en ligne")
                    .on_hover_text("Même lien ; les joueurs gardent leurs parties")
                    .clicked()
                {
                    order = Some(Order::Version(version.number));
                }
            });
        }
        ui.horizontal(|ui| {
            if !self.removing {
                self.removing = ui.button("Retirer le jeu…").clicked();
                return;
            }
            ui.label("Le lien ne répondra plus.");
            if ui.button("Oui, retirer").clicked() {
                order = Some(Order::Remove);
                self.removing = false;
            }
            if ui.button("Garder le jeu").clicked() {
                self.removing = false;
            }
        });
        ui.add_space(8.0);
        if let (Some(order), Some(project)) = (order, self.project.clone()) {
            self.ask(desk.clone(), &project, order);
        }
    }

    fn save(&mut self) -> Option<(PathBuf, PageSheet)> {
        let (project, sheet) = (self.project.clone()?, self.sheet.clone()?);
        match sheet.save(&project) {
            Ok(()) => {
                self.problem = None;
                Some((project, sheet))
            }
            Err(e) => {
                self.problem = Some(e.to_string());
                None
            }
        }
    }

    fn prepare(&mut self, state: &mut EditorState, desk: &Desk) {
        // Le jeu essayé puis envoyé est celui des fichiers.
        if !state.save_before_export() {
            return;
        }
        let Some((project, sheet)) = self.save() else {
            return;
        };
        let service = match self.service.trim() {
            "" => LOCAL_SERVICE,
            url => url,
        };
        self.editing = false;
        if let Err(e) = desk.prepare(&project, &sheet, Some(service)) {
            self.problem = Some(e.to_string());
            self.editing = true;
        }
    }

    fn capture(&mut self, state: &mut EditorState) {
        if self.save().is_none() {
            return;
        }
        match state.run_tool("publish_page", json!({ "capture": true })) {
            Ok(_) => {
                if let Some(sheet) = &mut self.sheet {
                    se_mcp::IMAGE_FILE.clone_into(&mut sheet.image);
                }
            }
            Err(e) => self.problem = Some(e),
        }
    }

    fn export(&mut self, state: &mut EditorState, desk: &Desk) {
        let Some((project, _)) = self.save() else {
            return;
        };
        match export_page(desk, &project, None) {
            Ok(summary) => {
                state.say(Severity::Info, summary);
                let folder = page_dir(&project);
                self.problem = Some(format!("Dossier prêt : {}", folder.display()));
            }
            Err(e) => self.problem = Some(e),
        }
    }
}

fn keys_ui(ui: &mut Ui, keys: &mut Vec<KeyLine>) {
    ui.label("Commandes");
    let mut removed = None;
    for (i, line) in keys.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            let field = egui::vec2(190.0, ui.spacing().interact_size.y);
            ui.add_sized(field, egui::TextEdit::singleline(&mut line.keys))
                .on_hover_text("Touches");
            ui.add_sized(field, egui::TextEdit::singleline(&mut line.action))
                .on_hover_text("Ce qu'elles font");
            if ui.small_button("Enlever").clicked() {
                removed = Some(i);
            }
        });
    }
    if let Some(i) = removed {
        keys.remove(i);
    }
    if ui.small_button("Ajouter une commande").clicked() {
        keys.push(KeyLine {
            keys: String::new(),
            action: String::new(),
        });
    }
}

fn issues_ui(ui: &mut Ui, issues: &[Issue]) {
    for issue in issues {
        let ink = if issue.blocking {
            color::error()
        } else {
            color::warn()
        };
        ui.label(RichText::new(format!("{} : {}", issue.place, issue.problem)).color(ink));
        note(ui, &issue.fix);
        ui.add_space(3.0);
    }
}

/// Lien, état et code à photographier.
fn link_ui(ui: &mut Ui, game: &Published) {
    ui.add(egui::Label::new(RichText::new(&game.link).monospace()).wrap());
    ui.horizontal(|ui| {
        if ui.button("Copier le lien").clicked() {
            ui.ctx().copy_text(game.link.clone());
        }
        if ui.button("Ouvrir la page").clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(&game.link));
        }
    });
    match game.state.as_str() {
        "review" => note(ui, "Une personne relit le jeu avant de l'ouvrir à tous."),
        "hidden" => note(
            ui,
            "Le jeu a été signalé : il est caché en attendant d'être relu.",
        ),
        "removed" => {
            ui.label(RichText::new(format!("Jeu retiré : {}", game.reason)).color(color::error()));
        }
        _ => {}
    }
    if game.link.starts_with("http://") {
        note(
            ui,
            "Essai sur ce PC : ce lien ne marche que depuis cet ordinateur.",
        );
        return;
    }
    let code = se_publish::qr_cells(&game.link);
    let Some(count) = Some(code.len()).filter(|n| *n > 0) else {
        return;
    };
    let (area, _) = ui.allocate_exact_size(egui::Vec2::splat(CODE_SIDE), egui::Sense::hover());
    ui.painter().rect_filled(area, 0.0, egui::Color32::WHITE);
    // Marge blanche de 4 cases : sans elle, un téléphone ne trouve pas le code.
    let cell = CODE_SIDE / (count + 8) as f32;
    for (y, line) in code.iter().enumerate() {
        for x in (0..line.len()).filter(|x| line[*x]) {
            let at = area.min + egui::vec2((x + 4) as f32, (y + 4) as f32) * cell;
            let dot = egui::Rect::from_min_size(at, egui::Vec2::splat(cell + 0.3));
            ui.painter().rect_filled(dot, 0.0, egui::Color32::BLACK);
        }
    }
}
