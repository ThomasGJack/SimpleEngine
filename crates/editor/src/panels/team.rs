//! Fenêtre « Serveur d'équipe » (phase 221) : entrer sur le serveur avec le lien reçu ou avec
//! l'adresse, le port, le nom et le mot de passe ; voir ses projets ; créer un serveur.
//!
//! Phase 222 : envoyer le projet ouvert à l'équipe, ouvrir un projet du serveur, suivre les
//! échanges et revenir à une version précédente.
//!
//! Le mot de passe se tape ici et nulle part ailleurs : aucun outil MCP ne le reçoit.

use std::collections::BTreeSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use egui::{RichText, Ui};
use se_team::client::{Invitation, ServerAddress, readable_fingerprint};
use se_team::sync::{Report, Step};
use serde_json::Value;

use super::team_bugs::BugsWindow;
use super::team_trials::TrialsWindow;
use super::team_work::WorkWindow;
use crate::state::{EditorState, Severity};
use crate::team::{Ask, Entry, InstallTarget, OpenTeam, install_command};
use crate::team_files::{Work, size_text};
use crate::theme::{self, color};

/// État de la fenêtre.
pub struct TeamWindow {
    /// Fenêtre ouverte.
    pub open: bool,
    /// Assistant « Créer un serveur d'équipe ».
    install: bool,
    link: String,
    password: String,
    again: String,
    address: String,
    port: String,
    name: String,
    code: String,
    user: String,
    host: String,
    /// Erreur de saisie, avant toute demande au serveur.
    problem: Option<String>,
    /// Nom du projet à créer sur le serveur.
    share_name: String,
    /// Fichiers ressemblant à un secret que la personne accepte d'envoyer.
    accepted: BTreeSet<String>,
    /// Historique affiché, version choisie et son nom.
    history: bool,
    version: Option<u64>,
    version_name: String,
    /// Retour en arrière à confirmer.
    confirm: bool,
    /// Fenêtre « Qui fait quoi ».
    pub work: WorkWindow,
    /// Fenêtre « Serveurs de test ».
    pub trials: TrialsWindow,
    /// Fenêtre « Bugs signalés ».
    pub bugs: BugsWindow,
}

impl Default for TeamWindow {
    fn default() -> Self {
        Self {
            open: false,
            install: false,
            link: String::new(),
            password: String::new(),
            again: String::new(),
            address: String::new(),
            port: se_team::DEFAULT_PORT.to_string(),
            name: String::new(),
            code: String::new(),
            user: "root".to_owned(),
            host: String::new(),
            problem: None,
            share_name: String::new(),
            accepted: BTreeSet::new(),
            history: false,
            version: None,
            version_name: String::new(),
            confirm: false,
            work: WorkWindow::default(),
            trials: TrialsWindow::default(),
            bugs: BugsWindow::default(),
        }
    }
}

fn secret(text: &mut String) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(text)
        .password(true)
        .desired_width(260.0)
}

pub(super) fn field<'a>(text: &'a mut String, hint: &str) -> egui::TextEdit<'a> {
    egui::TextEdit::singleline(text)
        .hint_text(hint)
        .desired_width(260.0)
}

/// Ligne d'un formulaire ; le nom du champ est lu par les lecteurs d'écran.
pub(super) fn row(ui: &mut Ui, name: &str, edit: egui::TextEdit<'_>) {
    let label = ui.label(name).id;
    ui.add(edit).labelled_by(label);
    ui.end_row();
}

pub(super) fn note(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(color::muted()).small());
}

impl TeamWindow {
    /// Affiche la fenêtre si elle est ouverte.
    pub fn show(&mut self, ctx: &egui::Context, state: &mut EditorState) {
        if let Some(asked) = state.team.open.take() {
            self.fill(asked);
        }
        if state.team.poll() {
            self.forget_secrets();
            self.link.clear();
            if let Some(saved) = state.team.saved() {
                let hello = format!("connecté au serveur d'équipe {}", saved.address);
                state.say(Severity::Info, hello);
            }
        }
        // Prêt pour le jour où il faudra retaper le mot de passe.
        if let Some(saved) = state.team.saved()
            && self.name.is_empty()
        {
            self.name.clone_from(&saved.name);
            self.address.clone_from(&saved.address.host);
            self.port = saved.address.port.to_string();
        }
        // Fenêtre fermée ou non, les fichiers partagés suivent.
        state.team_tick();
        if state.team.files.progress().is_some() || state.team.files.calling() {
            ctx.request_repaint_after(Duration::from_millis(150));
        } else if state.team.files.last.is_some() {
            ctx.request_repaint_after(Duration::from_secs(5));
        }
        self.work.show(ctx, state);
        self.trials.show(ctx, state);
        self.bugs.show(ctx, state);
        if !self.open {
            return;
        }
        if state.team.busy() {
            ctx.request_repaint_after(Duration::from_millis(100));
        } else if state.team.saved().is_some() {
            state.team.keep_fresh();
            ctx.request_repaint_after(Duration::from_secs(5));
        }
        let mut open = true;
        egui::Window::new("Serveur d'équipe")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::CENTER_TOP)
            .default_pos(ctx.content_rect().center_top() + egui::vec2(0.0, 90.0))
            .default_width(480.0)
            .show(ctx, |ui| {
                ui.set_width(480.0);
                self.ui(ui, state);
            });
        self.open = open;
        if !open {
            self.forget_secrets();
        }
    }

    /// Ouvre la fenêtre avec ce qu'une IA a rempli. Rien n'est envoyé sans la personne.
    fn fill(&mut self, asked: OpenTeam) {
        self.open = true;
        self.install = asked.install.is_some();
        if let Some((user, host)) = asked.install {
            (self.user, self.host) = (user, host);
        }
        if let Some(link) = asked.link {
            if link.contains('#') {
                self.link = link;
            } else if let Ok(a) = ServerAddress::parse(&link) {
                (self.address, self.port) = (a.host, a.port.to_string());
            } else {
                self.address = link;
            }
        }
    }

    fn forget_secrets(&mut self) {
        self.password.clear();
        self.again.clear();
        self.code.clear();
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut EditorState) {
        if self.install {
            self.install_ui(ui);
            return;
        }
        if state.team.saved().is_some() {
            if self.history {
                self.history_ui(ui, state);
            } else {
                self.projects_ui(ui, state);
            }
        } else if let Ask::Fingerprint(address, found) = state.team.ask.clone() {
            self.fingerprint_ui(ui, state, &address, &found);
        } else {
            self.entry_ui(ui, state);
        }
        if state.team.busy() {
            ui.horizontal(|ui| {
                ui.spinner();
                note(ui, "Demande au serveur…");
            });
        }
        let error = self.problem.as_ref().or(state.team.error.as_ref());
        if let Some(e) = error.or(state.team.files.error.as_ref()) {
            ui.add_space(4.0);
            ui.label(RichText::new(e).color(color::error()));
        }
    }

    fn entry_ui(&mut self, ui: &mut Ui, state: &mut EditorState) {
        let idle = !state.team.busy();
        theme::section(ui, "J'ai reçu un lien");
        ui.add(field(&mut self.link, "https://…/#invitation=…").desired_width(f32::INFINITY));
        if self.link.contains("#installation=") {
            note(
                ui,
                "Ce lien crée le compte administrateur : il s'ouvre dans un navigateur. \
                 Reviens ensuite ici avec le nom et le mot de passe choisis.",
            );
        } else if !self.link.trim().is_empty() {
            egui::Grid::new("equipe_lien")
                .num_columns(2)
                .show(ui, |ui| {
                    row(ui, "Mot de passe à choisir", secret(&mut self.password));
                    row(ui, "Encore une fois", secret(&mut self.again));
                });
            if ui
                .add_enabled(idle, egui::Button::new("Rejoindre l'équipe"))
                .clicked()
            {
                self.problem = self.join(state).err();
            }
            // Un seul formulaire à la fois : le mot de passe ne sert qu'à ce lien.
            return;
        }
        ui.add_space(8.0);
        theme::section(ui, "J'ai déjà un compte");
        egui::Grid::new("equipe_compte")
            .num_columns(2)
            .show(ui, |ui| {
                row(
                    ui,
                    "Adresse",
                    field(&mut self.address, "51.15.1.2 ou equipe.exemple.fr"),
                );
                row(ui, "Port", field(&mut self.port, "").desired_width(70.0));
                row(ui, "Nom", field(&mut self.name, ""));
                row(ui, "Mot de passe", secret(&mut self.password));
                if state.team.ask == Ask::Code {
                    row(
                        ui,
                        "Code du téléphone",
                        field(&mut self.code, "6 chiffres, ou un code de secours"),
                    );
                }
            });
        if ui
            .add_enabled(idle, egui::Button::new("Se connecter à l'équipe"))
            .clicked()
        {
            self.problem = self.sign_in(state).err();
        }
        ui.add_space(8.0);
        ui.separator();
        ui.horizontal(|ui| {
            note(ui, "Pas encore de serveur ?");
            if ui.button("Créer un serveur d'équipe…").clicked() {
                self.install = true;
            }
        });
    }

    fn join(&mut self, state: &mut EditorState) -> Result<(), String> {
        let invitation = Invitation::parse(&self.link).map_err(|e| e.to_string())?;
        if self.password != self.again {
            return Err("les deux mots de passe sont différents".to_owned());
        }
        if self.password.is_empty() {
            return Err("choisir un mot de passe".to_owned());
        }
        // L'empreinte est dans le lien : rien à comparer à la main.
        state.team.enter(
            invitation.address.clone(),
            invitation.fingerprint.clone(),
            Entry::Invitation(invitation, self.password.clone()),
        );
        Ok(())
    }

    fn sign_in(&mut self, state: &mut EditorState) -> Result<(), String> {
        let mut address = ServerAddress::parse(&self.address).map_err(|e| e.to_string())?;
        // « 51.15.1.2:8443 » collé en entier l'emporte sur la case du port.
        if address.port == se_team::DEFAULT_PORT {
            address.port = self
                .port
                .trim()
                .parse()
                .ok()
                .filter(|p| *p > 0)
                .ok_or_else(|| format!("port « {} » : un nombre de 1 à 65535", self.port.trim()))?;
        }
        if self.name.trim().is_empty() || self.password.is_empty() {
            return Err("remplir le nom et le mot de passe".to_owned());
        }
        let Some(fingerprint) = state.team.trusted(&address).map(str::to_owned) else {
            state.team.probe(address);
            return Ok(());
        };
        state.team.enter(
            address,
            fingerprint,
            Entry::Account(
                self.name.trim().to_owned(),
                self.password.clone(),
                self.code.trim().to_owned(),
            ),
        );
        Ok(())
    }

    fn fingerprint_ui(
        &mut self,
        ui: &mut Ui,
        state: &mut EditorState,
        address: &ServerAddress,
        found: &str,
    ) {
        theme::section(ui, "Première connexion à ce serveur");
        ui.label(format!(
            "{address} présente cette empreinte. Elle doit être la même que celle affichée dans \
             le panneau, page Serveur, ou donnée par l'administrateur."
        ));
        ui.add_space(4.0);
        ui.label(RichText::new(readable_fingerprint(found)).monospace());
        ui.add_space(4.0);
        note(
            ui,
            "Ton mot de passe n'a pas encore été envoyé. SimpleEngine retient ce serveur et \
             refusera ensuite tout autre à sa place.",
        );
        ui.horizontal(|ui| {
            if ui.button("C'est bien mon serveur").clicked() {
                state.team.answer_fingerprint(true);
                self.problem = self.sign_in(state).err();
            }
            if ui.button("Ce n'est pas lui").clicked() {
                state.team.answer_fingerprint(false);
                self.forget_secrets();
            }
        });
    }

    fn projects_ui(&mut self, ui: &mut Ui, state: &mut EditorState) {
        let Some(saved) = state.team.saved() else {
            return;
        };
        let panel = format!("https://{}/", saved.address);
        let who = format!("{} sur {}", saved.name, saved.address);
        let view = state.team.view().cloned().unwrap_or_default();
        theme::section(ui, view["team"].as_str().unwrap_or("Mon équipe"));
        ui.label(who);
        note(
            ui,
            match view["ai"].as_str() {
                Some("none") => "Ton IA n'a pas accès au serveur.",
                Some("read") => "Ton IA peut lire, sans rien changer.",
                Some(_) => "Ton IA a les mêmes droits que toi sur les projets.",
                None => "",
            },
        );
        ui.add_space(8.0);
        self.open_project_ui(ui, state);
        ui.add_space(8.0);
        theme::section(ui, "Mes projets");
        let idle = state.team.files.progress().is_none();
        let here = state
            .team_dir()
            .ok()
            .and_then(|d| state.team.files.linked(&d))
            .map(|l| l.project);
        let mut asked = None;
        let projects = view["projects"].as_array().map_or(&[][..], Vec::as_slice);
        if projects.is_empty() && state.team.view().is_some() {
            note(
                ui,
                "Aucun projet partagé avec toi pour l'instant. Un administrateur les crée et \
                 t'y ajoute depuis le panneau web.",
            );
        }
        egui::ScrollArea::vertical()
            .max_height(200.0)
            .show(ui, |ui| {
                for p in projects {
                    if project_row(ui, p, idle, here.as_deref()) {
                        asked = p["id"].as_str().map(str::to_owned);
                    }
                }
            });
        if let Some(id) = asked {
            let parent = state.projects_dir.clone();
            self.problem = if state.has_unsaved_changes() {
                Some("enregistre d'abord la scène ouverte (Ctrl+S)".to_owned())
            } else {
                state.team_open(&id, &parent, false, None).err()
            };
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Ouvrir le panneau web").clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(&panel));
            }
            if ui
                .add_enabled(!state.team.busy(), egui::Button::new("Relire les projets"))
                .clicked()
            {
                state.team.refresh();
            }
            if ui
                .add_enabled(
                    !state.team.busy(),
                    egui::Button::new("Quitter ce serveur d'équipe"),
                )
                .on_hover_text("Il faudra retaper le mot de passe pour revenir")
                .clicked()
            {
                state.team.sign_out();
            }
        });
    }

    fn install_ui(&mut self, ui: &mut Ui) {
        theme::section(ui, "Créer un serveur d'équipe");
        ui.label(
            "Il faut un serveur Linux (Debian, Ubuntu…) avec un accès administrateur. Une seule \
             commande installe tout, puis affiche le lien du panneau web : il s'ouvre dans un \
             navigateur pour créer ton compte.",
        );
        ui.add_space(6.0);
        theme::section(ui, "Depuis ce PC");
        egui::Grid::new("equipe_ssh").num_columns(2).show(ui, |ui| {
            row(ui, "Adresse du serveur", field(&mut self.host, "51.15.1.2"));
            row(
                ui,
                "Compte sur le serveur",
                field(&mut self.user, "root, debian, ubuntu…"),
            );
        });
        if ui.button("Installer par ssh").clicked() {
            self.problem = InstallTarget::new(&self.user, &self.host)
                .and_then(|t| t.open_terminal())
                .err();
        }
        note(
            ui,
            "Un terminal s'ouvre et ton propre ssh s'y connecte. S'il demande un mot de passe, \
             c'est à lui que tu réponds : SimpleEngine ne voit ni ta clé ni tes mots de \
             passe.",
        );
        ui.add_space(6.0);
        theme::section(ui, "Ou directement sur le serveur");
        ui.add(egui::Label::new(RichText::new(install_command()).monospace().small()).wrap());
        ui.horizontal(|ui| {
            if ui.button("Copier la commande d'installation").clicked() {
                ui.ctx().copy_text(install_command());
            }
            if ui.button("J'ai déjà un accès").clicked() {
                self.install = false;
                self.problem = None;
            }
        });
        if let Some(e) = &self.problem {
            ui.label(RichText::new(e).color(color::error()));
        }
    }
}

/// Ligne d'un projet du serveur ; `true` si la personne veut l'ouvrir. `here` : projet déjà ouvert.
fn project_row(ui: &mut Ui, p: &Value, idle: bool, here: Option<&str>) -> bool {
    let mut open = false;
    ui.horizontal(|ui| {
        ui.label(p["name"].as_str().unwrap_or("?"));
        ui.label(
            RichText::new(p["role"].as_str().unwrap_or(""))
                .small()
                .color(color::accent()),
        );
        let members = p["members"].as_u64().unwrap_or(0);
        note(
            ui,
            &format!("{members} membre{}", if members > 1 { "s" } else { "" }),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if here.is_some() && p["id"].as_str() == here {
                note(ui, "ouvert ici");
            } else {
                open = ui
                    .add_enabled(idle, egui::Button::new("Ouvrir ce projet"))
                    .on_hover_text("Ses fichiers arrivent dans ton dossier de projets")
                    .clicked();
            }
        });
    });
    if let Some(text) = p["description"].as_str().filter(|d| !d.is_empty()) {
        note(ui, text);
    }
    ui.add_space(4.0);
    open
}

/// « il y a 5 min » : pas de fuseau horaire à connaître.
pub(super) fn ago(time: u64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    match now.saturating_sub(time) {
        0..=59 => "à l'instant".to_owned(),
        s @ 60..=3_599 => format!("il y a {} min", s / 60),
        s @ 3_600..=86_399 => format!("il y a {} h", s / 3_600),
        s => format!("il y a {} j", s / 86_400),
    }
}

/// « Léa » ou « IA de Léa ».
pub(super) fn person(v: &Value) -> String {
    person_of(v["who"].as_str().unwrap_or("?"), v["ai"] == true)
}

pub(super) fn person_of(who: &str, ai: bool) -> String {
    if ai {
        format!("IA de {who}")
    } else {
        who.to_owned()
    }
}

fn what(v: &Value) -> String {
    let count = v["count"].as_u64().unwrap_or(0);
    let one = || v["changes"].as_object()?.iter().next();
    match (v["message"].as_str(), one()) {
        (Some(m), _) if !m.is_empty() => m.to_owned(),
        (_, Some((path, to))) if count == 1 && to.is_null() => format!("Suppression de {path}"),
        (_, Some((path, _))) if count == 1 => path.clone(),
        _ => se_command::count(usize::try_from(count).unwrap_or(0), "fichier"),
    }
}

/// Fichiers laissés de côté, avec leur raison.
fn aside(ui: &mut Ui, title: &str, list: &[se_team::sync::Aside]) {
    if list.is_empty() {
        return;
    }
    ui.collapsing(format!("{title} ({})", list.len()), |ui| {
        for a in list.iter().take(100) {
            ui.label(RichText::new(&a.path).small());
            note(ui, &a.why);
        }
    });
}

impl TeamWindow {
    /// Le projet ouvert : l'envoyer, ou suivre ses échanges.
    fn open_project_ui(&mut self, ui: &mut Ui, state: &mut EditorState) {
        theme::section(ui, "Projet ouvert");
        if let Some((work, p)) = state.team.files.progress()
            && work != Work::Sync(false)
        {
            let step = match (work, p.step) {
                (_, Step::Reading) => "Lecture des fichiers",
                (_, Step::Receiving) => "Réception",
                (_, Step::Sending) => "Envoi",
            };
            ui.label(format!(
                "{step} : {} sur {}",
                size_text(p.done),
                size_text(p.total)
            ));
            let part = p.done as f32 / p.total.max(1) as f32;
            ui.add(egui::ProgressBar::new(part));
            note(
                ui,
                "Tu peux continuer à travailler. Après une coupure, l'échange reprend où il en \
                 était.",
            );
            if ui.button("Arrêter l'échange").clicked() {
                state.team.files.stop();
            }
            return;
        }
        let Ok(dir) = state.team_dir() else {
            note(ui, "Aucun projet ouvert.");
            return;
        };
        if let Some(link) = state.team.files.linked(&dir) {
            self.shared_ui(ui, state, &link);
        } else if let Some(report) = state.team.files.report.clone() {
            self.report_ui(ui, state, &report);
        } else {
            note(
                ui,
                "Il n'est que sur ce PC. Envoyé à l'équipe, il reste ici et ses changements \
                 s'échangent tout seuls.",
            );
            if ui.button("Envoyer ce projet…").clicked() {
                self.accepted.clear();
                self.share_name = state
                    .project
                    .as_ref()
                    .map(|p| p.settings.name.clone())
                    .unwrap_or_default();
                self.problem = state.team_examine(None).err();
            }
        }
    }

    /// Ce qui va partir : rien n'est envoyé avant cet accord.
    fn report_ui(&mut self, ui: &mut Ui, state: &mut EditorState, report: &Report) {
        ui.label(format!(
            "{} à envoyer, {}",
            se_command::count(report.files, "fichier"),
            size_text(report.bytes)
        ));
        if state.has_unsaved_changes() {
            note(
                ui,
                "La scène ouverte a des changements pas encore enregistrés : ils partiront après \
                 Ctrl+S.",
            );
        }
        if !report.suspects.is_empty() {
            ui.label(
                RichText::new(
                    "Ces fichiers ressemblent à des secrets. Coche seulement ceux que toute \
                     l'équipe peut voir.",
                )
                .color(color::warn()),
            );
            for s in report.suspects.iter().take(20) {
                let mut yes = self.accepted.contains(&s.path);
                if ui
                    .checkbox(&mut yes, &s.path)
                    .on_hover_text(&s.why)
                    .changed()
                {
                    if yes {
                        self.accepted.insert(s.path.clone());
                    } else {
                        self.accepted.remove(&s.path);
                    }
                }
            }
        }
        egui::ScrollArea::vertical()
            .id_salt("equipe_a_envoyer")
            .max_height(160.0)
            .show(ui, |ui| {
                ui.collapsing("Les plus gros fichiers", |ui| {
                    for (path, size) in &report.biggest {
                        note(ui, &format!("{path}, {}", size_text(*size)));
                    }
                });
                aside(ui, "Laissés de côté", &report.ignored);
                aside(ui, "À renommer pour être partagés", &report.refused);
            });
        egui::Grid::new("equipe_envoi")
            .num_columns(2)
            .show(ui, |ui| {
                row(ui, "Nom sur le serveur", field(&mut self.share_name, ""));
            });
        ui.horizontal(|ui| {
            if ui.button("Envoyer à l'équipe").clicked() {
                let accepted = self.accepted.iter().cloned().collect();
                self.problem = state
                    .team_send(&self.share_name, accepted, false, None)
                    .err();
            }
            if ui.button("Ne pas envoyer").clicked() {
                state.team.files.report = None;
            }
        });
    }

    fn shared_ui(&mut self, ui: &mut Ui, state: &mut EditorState, link: &se_team::sync::Linked) {
        ui.label(format!("« {} », partagé avec l'équipe", link.name));
        let connected = state.team.saved().map(|s| s.address.to_string());
        if connected.as_ref() != Some(&link.server) {
            note(
                ui,
                &format!(
                    "Il est partagé par un autre serveur, {} : connecte-toi à celui-là pour \
                     échanger.",
                    link.server
                ),
            );
        }
        let files = &state.team.files;
        if let Some(last) = &files.last {
            note(
                ui,
                &format!(
                    "Version {}. {}",
                    last.version,
                    if files.error.is_some() {
                        "Hors ligne : tes changements partiront au retour du serveur."
                    } else if last.kept_here.is_empty() && last.waiting.is_empty() {
                        "Tout est à jour."
                    } else {
                        "À jour, sauf ce qui suit."
                    }
                ),
            );
            let (kept, waiting) = (last.kept_here.clone(), last.waiting.clone());
            let (secret, kept): (Vec<_>, Vec<_>) = kept
                .into_iter()
                .partition(|a| a.why.starts_with("ressemble"));
            for s in secret.iter().take(5) {
                ui.horizontal(|ui| {
                    ui.label(&s.path);
                    note(ui, &format!("reste ici : {}", s.why));
                    if ui.button("Envoyer quand même").clicked() {
                        self.problem = state.team_accept(s.path.clone()).err();
                    }
                });
            }
            aside(ui, "Gardés sur ce PC", &kept);
            aside(ui, "En attente ici", &waiting);
        } else if files.error.is_none() {
            note(ui, "Premier échange en cours…");
        }
        let idle = state.team.files.progress().is_none();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(idle, egui::Button::new("Échanger maintenant"))
                .on_hover_text("Sinon, toutes les 15 secondes et à chaque enregistrement")
                .clicked()
            {
                self.problem = state.team_sync("", true, false, None).err();
            }
            if ui.button("Qui fait quoi").clicked() {
                self.work.open = true;
            }
            if ui.button("Serveurs de test").clicked() {
                self.trials.open = true;
            }
            if ui.button("Bugs signalés").clicked() {
                self.bugs.open = true;
            }
            if ui
                .button("Aperçus et démos")
                .on_hover_text("Images, vidéos et liens de démo, dans le panneau web")
                .clicked()
            {
                self.problem = state
                    .demos_page()
                    .map(|url| {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(&url));
                    })
                    .err();
            }
            if ui.button("Historique du projet").clicked() {
                self.history = true;
                self.version = None;
                self.problem = state.team_ask(None).err();
            }
            if ui
                .add_enabled(idle, egui::Button::new("Ne plus partager ici"))
                .on_hover_text(
                    "Le dossier redevient un projet de ce PC, avec tous ses fichiers. Rien ne \
                     change pour l'équipe.",
                )
                .clicked()
            {
                self.problem = state.team_unlink().err();
            }
        });
    }

    fn history_ui(&mut self, ui: &mut Ui, state: &mut EditorState) {
        theme::section(ui, "Historique du projet");
        let calling = state.team.files.calling();
        if state.team.files.history.is_none() && !calling && state.team.files.error.is_none() {
            // Un échange vient de le faire changer.
            self.problem = state.team_ask(None).err();
        }
        let list = state.team.files.history.clone().unwrap_or_default();
        let versions = list.as_array().map_or(&[][..], Vec::as_slice);
        egui::ScrollArea::vertical()
            .id_salt("equipe_historique")
            .max_height(300.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                for v in versions {
                    let n = v["n"].as_u64().unwrap_or(0);
                    let name = v["label"].as_str().unwrap_or_default();
                    let mut line = format!("{n}. {}", what(v));
                    if !name.is_empty() {
                        line = format!("{n}. {name} : {}", what(v));
                    }
                    let chosen = self.version == Some(n);
                    if ui
                        .add(egui::Button::selectable(chosen, line).truncate())
                        .clicked()
                    {
                        self.version = Some(n);
                        self.version_name = name.to_owned();
                        self.confirm = false;
                    }
                    let time = ago(v["time"].as_u64().unwrap_or(0));
                    note(ui, &format!("     {}, {time}", person(v)));
                }
            });
        if let Some(n) = self.version {
            ui.add_space(6.0);
            egui::Grid::new("equipe_version")
                .num_columns(2)
                .show(ui, |ui| {
                    let name = field(&mut self.version_name, "Démo du lundi");
                    row(ui, "Nom de la version", name);
                });
            let last = versions.first().and_then(|v| v["n"].as_u64());
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!calling, egui::Button::new("Garder ce nom"))
                    .clicked()
                {
                    let body = serde_json::json!({ "label": self.version_name });
                    let path = format!("versions/{n}/label");
                    self.problem = state.team_ask(Some((&path, body))).err();
                }
                let back = egui::Button::new("Revenir à cette version…");
                if ui.add_enabled(!calling && last != Some(n), back).clicked() {
                    self.confirm = true;
                }
            });
            if self.confirm {
                ui.label(format!(
                    "Tout le projet redevient comme à la version {n}, chez toute l'équipe. C'est \
                     une nouvelle version : rien n'est perdu."
                ));
                if ui.button("Oui, revenir à cette version").clicked() {
                    self.confirm = false;
                    let body = serde_json::json!({ "version": n });
                    self.problem = state.team_ask(Some(("restore", body))).err();
                }
            }
        }
        ui.add_space(6.0);
        if ui.button("Revenir aux projets").clicked() {
            self.history = false;
            self.problem = None;
        }
    }
}
