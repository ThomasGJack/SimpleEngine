//! Modifications non enregistrées : confirmation avant de quitter, de créer une scène ou
//! d'en ouvrir une autre, et proposition de restaurer une sauvegarde automatique.

use std::path::PathBuf;

use egui::RichText;

use super::{EditorUi, Viewer};
use crate::state::EditorState;
use crate::theme::color;
use crate::viewport::Viewport;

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
                state.new_scene();
                self.want_frame_all = true;
            }
            DiscardAction::Open(path) => {
                state.open_scene(&path);
                self.want_frame_all = true;
                self.want_scene_view = true;
            }
            DiscardAction::Project(action) => self.change_project(action, state),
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
                    ui.label(RichText::new(path.display().to_string()).color(color::MUTED));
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
                    state.restore_autosave();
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
                    ui.label(RichText::new(format!("• {scene}")).color(color::MUTED));
                }
                if code_dirty && let Some(script) = &self.code.open {
                    ui.label(RichText::new(format!("• script {script}")).color(color::MUTED));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new("Enregistrer").color(color::ACCENT))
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
                    state.discard_autosave();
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
