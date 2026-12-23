//! Panneau du tutoriel (phase 109) : étape en cours à droite de la fenêtre, et cadre animé
//! autour du bouton à utiliser. La logique est dans [`crate::tutorial`].

use egui::{Margin, RichText, Stroke, StrokeKind, Ui};

use super::EditorUi;
use crate::state::{EditorState, Severity};
use crate::theme::{self, color};
use crate::tutorial::{Step, Target};

/// Page du wiki pour continuer après le tutoriel.
const NEXT_PAGE: &str = "https://github.com/ThomasGJack/SimpleEngine/wiki/Creer-son-jeu-de-zero";
/// Page d'aide en cas de problème.
pub(super) const HELP_PAGE: &str =
    "https://github.com/ThomasGJack/SimpleEngine/wiki/Ca-ne-marche-pas";

/// Cadre autour de `response` si l'étape en cours demande ce bouton.
pub(super) fn spotlight(
    ctx: &egui::Context,
    state: &EditorState,
    target: Target,
    response: &egui::Response,
) {
    let wanted = state
        .tutorial
        .as_ref()
        .and_then(|t| t.step.target())
        .or_else(|| state.guide.as_ref()?.step()?.target)
        .is_some_and(|t| t == target);
    if !wanted {
        return;
    }
    let time = ctx.input(|i| i.time);
    let pulse = 0.6 + 0.4 * (time * 4.0).sin().abs() as f32;
    ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("tutoriel_cadre"),
    ))
    .rect_stroke(
        response.rect.expand(3.0),
        theme::CONTROL_RADIUS,
        Stroke::new(2.0, color::accent().gamma_multiply(pulse)),
        StrokeKind::Outside,
    );
    ctx.request_repaint_after(std::time::Duration::from_millis(50));
}

/// Un guillemet ne reste pas seul en bout de ligne.
pub(super) fn unbroken(text: &str) -> String {
    text.replace("« ", "«\u{a0}")
        .replace(" »", "\u{a0}»")
        .replace(" :", "\u{a0}:")
}

impl EditorUi {
    /// Panneau de droite, s'il y a un tutoriel en cours.
    pub(super) fn tutorial_panel(&mut self, ui: &mut Ui, state: &mut EditorState) {
        let Some(step) = state.tutorial.as_ref().map(|t| t.step) else {
            return;
        };
        egui::Panel::right("tutoriel")
            .resizable(false)
            .exact_size(290.0)
            .frame(
                egui::Frame::new()
                    .fill(color::panel())
                    .inner_margin(Margin::same(16)),
            )
            .show(ui, |ui| {
                let done = step.number() - 1;
                theme::section(ui, "Tutoriel");
                ui.add(
                    egui::ProgressBar::new(done as f32 / Step::count() as f32)
                        .desired_height(6.0)
                        .fill(color::accent()),
                );
                ui.add_space(4.0);
                if step != Step::Done {
                    ui.label(
                        RichText::new(format!("Étape {} sur {}", step.number(), Step::count()))
                            .color(color::muted())
                            .small(),
                    );
                }
                ui.add_space(8.0);
                ui.label(RichText::new(step.title()).size(20.0).strong());
                ui.add_space(6.0);
                if !select_first(ui, state) {
                    ui.label(RichText::new(unbroken(step.instructions())).size(14.0));
                }
                ui.add_space(12.0);
                if step == Step::Build {
                    build_state(ui, state);
                }
                if step == Step::Done {
                    finished(ui, state);
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    if ui
                        .button("Quitter le tutoriel")
                        .on_hover_text("L'avancement est gardé : menu Aide pour reprendre")
                        .clicked()
                    {
                        state.stop_tutorial();
                    }
                    if step != Step::Done && ui.button("Passer cette étape").clicked() {
                        state.skip_tutorial_step();
                    }
                });
            });
    }
}

/// Un clic dans le vide a désélectionné l'objet de l'étape : sans lui, l'Inspecteur est vide et
/// ses boutons n'existent pas. Dit quoi faire à la place des instructions ; `false` si tout va
/// bien.
pub(super) fn select_first(ui: &mut Ui, state: &mut EditorState) -> bool {
    let Some(id) = state.step_selection() else {
        return false;
    };
    let name = state.name_of(id).unwrap_or_default();
    let text = format!(
        "L'Inspecteur montre les réglages de l'objet choisi. Clique d'abord sur « {name} », dans la \
         vue ou dans le panneau Objets."
    );
    ui.label(RichText::new(unbroken(&text)).size(14.0));
    ui.add_space(8.0);
    if theme::accent_button(ui, &format!("Choisir « {name} »")).clicked() {
        state.select([id]);
    }
    true
}

/// Étape « Compile ton jeu » : en cours, ou l'erreur et où trouver de l'aide.
fn build_state(ui: &mut Ui, state: &EditorState) {
    if state.build_running() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Préparation du jeu…");
        });
    } else if let Some((_, Err(e))) = se_mcp::last_build(&state.engine.world) {
        ui.label(RichText::new(e).color(color::error()));
        ui.hyperlink_to("Page d'aide", HELP_PAGE);
    }
}

/// Fin du tutoriel : le jeu compilé et la suite.
fn finished(ui: &mut Ui, state: &mut EditorState) {
    if se_mcp::last_build_output(&state.engine.world).is_some()
        && theme::accent_button(ui, "Lancer le jeu compilé").clicked()
        && let Err(e) = state.run_built_game()
    {
        state.say(Severity::Error, e);
    }
    if state.built_folder().is_some() && ui.button("Ouvrir le dossier du jeu").clicked() {
        state.open_built_folder();
    }
    ui.add_space(8.0);
    ui.hyperlink_to("Créer son jeu de zéro", NEXT_PAGE);
}
