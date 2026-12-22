//! Fenêtre « Mettre à jour le projet » (phase 157) : aperçu des changements, mise à jour et
//! retour arrière.

use egui::RichText;
use se_build::upgrade::{self, UpgradePlan, WriteOp};

use super::EditorUi;
use crate::state::{EditorState, Severity};
use crate::theme::color;

/// État de la fenêtre.
#[derive(Default)]
pub struct CompatWindow {
    /// Fenêtre visible.
    pub open: bool,
    plan: Option<Result<UpgradePlan, String>>,
    /// Refus du retour arrière (fichier retouché depuis) : le prochain clic confirme.
    refused: Option<String>,
    /// Projet de l'aperçu ([`EditorState::project_generation`]).
    project: u64,
}

enum Action {
    Apply,
    Rollback { force: bool },
    Refresh,
}

impl CompatWindow {
    /// Ouvre la fenêtre et recalcule l'aperçu.
    pub fn show(&mut self, state: &EditorState) {
        self.open = true;
        self.refused = None;
        self.plan = Some(state.upgrade_plan());
        self.project = state.project_generation;
    }
}

/// Écrit `ops` et recharge la scène ouverte, qui a pu être convertie.
fn write(state: &mut EditorState, ops: &[WriteOp]) -> Result<(), String> {
    if state.has_unsaved_changes() {
        return Err("enregistrer la scène ouverte avant de continuer".to_owned());
    }
    upgrade::apply(ops).map_err(|e| e.to_string())?;
    if let Some(scene) = state.scene_path.clone() {
        state.open_scene(&scene);
    }
    Ok(())
}

impl EditorUi {
    pub(super) fn compat_window(&mut self, ctx: &egui::Context, state: &mut EditorState) {
        if !self.compat.open {
            return;
        }
        // Projet changé pendant que la fenêtre est ouverte.
        if self.compat.project != state.project_generation {
            self.compat.show(state);
        }
        let mut open = true;
        let mut action = None;
        egui::Window::new("Mettre à jour le projet")
            .open(&mut open)
            .default_width(620.0)
            .show(ctx, |ui| {
                match &self.compat.plan {
                    Some(Ok(plan)) => plan_ui(ui, plan, &mut action),
                    Some(Err(e)) => {
                        ui.colored_label(color::muted(), e);
                    }
                    None => {}
                }
                ui.separator();
                if let Some(message) = &self.compat.refused {
                    ui.label(message);
                }
                ui.horizontal(|ui| {
                    if ui.button("Actualiser").clicked() {
                        action = Some(Action::Refresh);
                    }
                    let last = state
                        .project_file()
                        .ok()
                        .and_then(|f| upgrade::backups(&f).into_iter().rfind(|b| !b.restored));
                    if let Some(backup) = last {
                        let force = self.compat.refused.is_some();
                        let text = if force {
                            "Revenir en arrière quand même".to_owned()
                        } else {
                            format!("Annuler la mise à jour vers {}", backup.to)
                        };
                        if ui.button(text).clicked() {
                            action = Some(Action::Rollback { force });
                        }
                    }
                });
            });
        self.compat.open = open;
        match action {
            Some(Action::Apply) => {
                let Some(Ok(plan)) = &self.compat.plan else {
                    return;
                };
                let done = plan
                    .ops()
                    .map_err(|e| e.to_string())
                    .and_then(|(_, ops)| write(state, &ops));
                match done {
                    Ok(()) => state.say(Severity::Info, "projet mis à jour"),
                    Err(e) => state.say(Severity::Error, e),
                }
                self.compat.show(state);
            }
            Some(Action::Rollback { force }) => {
                let done = state.project_file().and_then(|file| {
                    let (_, ops) = upgrade::rollback(&file, force).map_err(|e| e.to_string())?;
                    write(state, &ops)
                });
                match done {
                    Ok(()) => {
                        state.say(Severity::Info, "projet revenu avant la mise à jour");
                        self.compat.show(state);
                    }
                    Err(e) => self.compat.refused = Some(e),
                }
            }
            Some(Action::Refresh) => self.compat.show(state),
            None => {}
        }
    }
}

fn plan_ui(ui: &mut egui::Ui, plan: &UpgradePlan, action: &mut Option<Action>) {
    ui.label(RichText::new(plan.summary()).strong());
    egui::ScrollArea::vertical()
        .max_height(320.0)
        .show(ui, |ui| {
            for file in &plan.files {
                ui.collapsing(&file.path, |ui| {
                    for change in &file.changes {
                        ui.label(change);
                    }
                    for (line, before, after) in &file.preview {
                        ui.label(
                            RichText::new(format!("{line} − {before}"))
                                .monospace()
                                .color(color::muted()),
                        );
                        ui.label(RichText::new(format!("{line} + {after}")).monospace());
                    }
                });
            }
            for fix in &plan.manual {
                ui.label(format!("{}:{} {}", fix.path, fix.line, fix.message));
            }
        });
    if !plan.is_empty()
        && ui
            .button("Mettre à jour")
            .on_hover_text("Les fichiers d'origine sont gardés : le retour arrière reste possible.")
            .clicked()
    {
        *action = Some(Action::Apply);
    }
}
