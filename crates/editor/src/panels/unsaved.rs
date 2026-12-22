//! Modifications non enregistrées : confirmation avant de quitter, de créer une scène ou
//! d'en ouvrir une autre, et proposition de restaurer une sauvegarde automatique.

use std::path::PathBuf;

use egui::RichText;

use super::{EditorUi, Viewer};
use crate::state::EditorState;
use crate::theme::color;
use crate::viewport::Viewport;

/// Fenêtre « Nouvelle scène ».
pub(super) struct NewSceneForm {
    name: String,
    start: bool,
}

impl Default for NewSceneForm {
    fn default() -> Self {
        Self {
            name: String::new(),
            start: true,
        }
    }
}

/// Action qui ferait perdre les modifications non enregistrées.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscardAction {
    /// Fermer l'éditeur.
    Quit,
    /// Nouvelle scène vide.
    NewScene,
    /// Ouvrir une autre scène.
    Open(PathBuf),
    /// Changer de projet (phase 108).
    Project(ProjectAction),
}

/// Projet à ouvrir à la place du projet actuel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectAction {
    /// Dossier ou fichier `.seproj`.
    Open(PathBuf),
    /// Nouveau projet : nom, dossier parent, modèle.
    Create {
        /// Nom affiché.
        name: String,
        /// Dossier qui contiendra le projet.
        parent: PathBuf,
        /// Identifiant du modèle.
        template: String,
    },
    /// Copie d'un exemple : identifiant, dossier parent.
    Example(String, PathBuf),
    /// Tutoriel : dossier parent du projet, reprise de celui en cours.
    Tutorial(PathBuf, bool),
    /// Parcours guidé : dossier parent du projet, nom du parcours.
    Guide(PathBuf, String),
}

impl DiscardAction {
    /// Le script ouvert dans le panneau Code serait perdu aussi.
    fn closes_code(&self) -> bool {
        matches!(self, Self::Quit | Self::Project(_))
    }
}

impl EditorUi {
    /// Demande `action` : exécutée tout de suite s'il n'y a rien à perdre, sinon une fenêtre
    /// propose d'enregistrer d'abord.
    pub fn request_discard(&mut self, action: DiscardAction, state: &mut EditorState) {
        let code_dirty = action.closes_code() && self.code.is_dirty();
        if state.has_unsaved_changes() || code_dirty {
            self.confirm_discard = Some(action);
        } else {
            self.perform_discard(action, state);
        }
    }

    fn perform_discard(&mut self, action: DiscardAction, state: &mut EditorState) {
        match action {
            DiscardAction::Quit => self.exit_requested = true,
            DiscardAction::NewScene => {
                self.new_scene = Some(NewSceneForm::default());
            }
            DiscardAction::Open(path) => {
                state.open_scene(&path);
                self.want_frame_all = true;
                self.want_scene_view = true;
            }
            DiscardAction::Project(action) => self.change_project(action, state),
        }
    }

    /// Fenêtre « Nouvelle scène » : nom, et scène de départ ou non.
    pub(super) fn new_scene_window(&mut self, ctx: &egui::Context, state: &mut EditorState) {
        let Some(mut form) = self.new_scene.take() else {
            return;
        };
        let mut open = true;
        let mut create = false;
        egui::Window::new("Nouvelle scène")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(380.0)
            .show(ctx, |ui| {
                ui.label("Nom de la scène");
                let field = ui.add(
                    egui::TextEdit::singleline(&mut form.name)
                        .hint_text("niveau 2")
                        .desired_width(f32::INFINITY),
                );
                let plan = state.planned_scene(&form.name);
                match &plan {
                    Err(e) if !form.name.is_empty() => {
                        ui.label(RichText::new(e).color(color::warn()));
                    }
                    _ => {}
                }
                if state.project.is_some() {
                    ui.checkbox(&mut form.start, "Scène de départ du jeu")
                        .on_hover_text("Le jeu s'ouvre sur cette scène");
                }
                ui.add_space(8.0);
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.add_enabled_ui(plan.is_ok(), |ui| {
                    create = crate::theme::accent_button(ui, "Créer la scène").clicked();
                });
                create |= enter && plan.is_ok();
                if form.name.is_empty() && !field.has_focus() {
                    field.request_focus();
                }
            });
        if create {
            let start = form.start && state.project.is_some();
            match state.create_scene(&form.name, start) {
                Ok(_) => {
                    self.want_frame_all = true;
                    self.want_scene_view = true;
                }
                Err(e) => state.say(crate::state::Severity::Error, e),
            }
        } else if open {
            self.new_scene = Some(form);
        }
    }

    /// Fenêtres « modifications non enregistrées » et « sauvegarde automatique trouvée ».
    pub(super) fn unsaved_windows(
        &mut self,
        ctx: &egui::Context,
        state: &mut EditorState,
        viewport: &mut Viewport,
    ) {
        if let Some(action) = self.confirm_discard.clone() {
            self.confirm_window(ctx, state, viewport, action);
        }
        if let Some(path) = state.autosave_offer.clone() {
            let mut choice = None;
            egui::Window::new("Sauvegarde automatique trouvée")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .default_width(420.0)
                .show(ctx, |ui| {
                    ui.label(
                        "L'éditeur s'est fermé sans enregistrer cette scène. Une sauvegarde \
                         automatique plus récente existe :",
                    );
                    ui.label(RichText::new(path.display().to_string()).color(color::muted()));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Restaurer").clicked() {
                            choice = Some(true);
                        }
                        if ui.button("Ignorer et supprimer").clicked() {
                            choice = Some(false);
                        }
                    });
                });
            match choice {
                Some(true) => {
                    // Un échec est écrit dans la console.
                    let _ = state.restore_autosave();
                    self.want_frame_all = true;
                }
                Some(false) => state.discard_autosave(),
                None => {}
            }
        }
    }

    fn confirm_window(
        &mut self,
        ctx: &egui::Context,
        state: &mut EditorState,
        viewport: &mut Viewport,
        action: DiscardAction,
    ) {
        let what = match &action {
            DiscardAction::Quit => "avant de quitter",
            DiscardAction::NewScene => "avant de créer une nouvelle scène",
            DiscardAction::Open(_) => "avant d'ouvrir une autre scène",
            DiscardAction::Project(_) => "avant de changer de projet",
        };
        let scene_dirty = state.has_unsaved_changes();
        let code_dirty = action.closes_code() && self.code.is_dirty();
        let mut choice = None;
        egui::Window::new("Modifications non enregistrées")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.label(format!("Enregistrer les modifications {what} ?"));
                if scene_dirty {
                    let scene = state.scene_path.as_ref().map_or_else(
                        || "scène sans titre".to_owned(),
                        |p| p.display().to_string(),
                    );
                    ui.label(RichText::new(format!("• {scene}")).color(color::muted()));
                }
                if code_dirty && let Some(script) = &self.code.open {
                    ui.label(RichText::new(format!("• script {script}")).color(color::muted()));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new("Enregistrer").color(color::accent()))
                        .clicked()
                    {
                        choice = Some(Choice::Save);
                    }
                    if ui.button("Ne pas enregistrer").clicked() {
                        choice = Some(Choice::Discard);
                    }
                    if ui.button("Annuler").clicked() {
                        choice = Some(Choice::Cancel);
                    }
                });
            });
        match choice {
            Some(Choice::Save) => {
                if scene_dirty {
                    // Une partie en cours est d'abord arrêtée : on enregistre la scène éditée.
                    state.stop();
                    state.save_scene();
                }
                if code_dirty {
                    Viewer {
                        ui_state: self,
                        state,
                        viewport,
                    }
                    .code_save();
                }
                // Échec d'enregistrement (disque plein…) : la fenêtre reste, rien n'est perdu.
                let code_left = action.closes_code() && self.code.is_dirty();
                if !state.has_unsaved_changes() && !code_left {
                    self.confirm_discard = None;
                    self.perform_discard(action, state);
                }
            }
            Some(Choice::Discard) => {
                self.confirm_discard = None;
                if scene_dirty {
                    state.clear_autosave();
                }
                self.perform_discard(action, state);
            }
            Some(Choice::Cancel) => self.confirm_discard = None,
            None => {}
        }
    }
}

/// Bouton choisi dans la fenêtre de confirmation.
#[derive(Debug, Clone, Copy)]
enum Choice {
    Save,
    Discard,
    Cancel,
}
