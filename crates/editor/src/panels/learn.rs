//! Panneau « Apprendre » : parcours guidés, exemples et recherche dans l'aide ; bulles d'aide ;
//! déroulé du parcours en cours. La logique est dans [`crate::guides`].

use egui::{CornerRadius, Margin, RichText, Ui};

use super::unsaved::{DiscardAction, ProjectAction};
use super::{EditorUi, tutorial};
use crate::guides::help::{self, Article, Open, WIKI};
use crate::guides::paths::{FIRST_PHRASE, GUIDES, Goal};
use crate::state::EditorState;
use crate::theme::{self, color};

/// État du panneau.
#[derive(Default)]
pub(super) struct LearnPanel {
    pub(super) open: bool,
    query: String,
    /// Article demandé par une bulle : montré seul.
    article: Option<&'static Article>,
}

/// Demande faite dans le panneau, exécutée après le dessin.
enum Ask {
    Open(Open),
    Tutorial(bool),
}

impl EditorUi {
    /// Ouvre le panneau « Apprendre ».
    pub fn open_learn(&mut self) {
        self.welcome.open = false;
        self.learn.open = true;
        self.learn.article = None;
    }

    /// Ouvre l'aide sur l'article `id` ([`help::ARTICLES`]), ou sur la recherche de `id` s'il
    /// n'existe pas.
    pub fn open_help(&mut self, id: &str) {
        self.open_learn();
        self.learn.article = help::article(id);
        self.learn.query = if self.learn.article.is_some() {
            String::new()
        } else {
            id.to_owned()
        };
    }

    /// Commence le parcours `id` ([`GUIDES`]) dans un projet neuf, après avoir proposé
    /// d'enregistrer celui qui est ouvert.
    pub fn open_guide(&mut self, id: &str, state: &mut EditorState) {
        let action = ProjectAction::Guide(state.projects_dir.clone(), id.to_owned());
        self.request_discard(DiscardAction::Project(action), state);
    }

    pub(super) fn learn_panel(&mut self, ui: &mut Ui, state: &mut EditorState) {
        if state.guide.is_some() {
            guide_panel(ui, state);
            return;
        }
        if !self.learn.open || state.tutorial.is_some() {
            return;
        }
        let mut ask = None;
        side_panel("apprendre").show(ui, |ui| {
            ui.horizontal(|ui| {
                theme::section(ui, "Apprendre");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Fermer l'aide").clicked() {
                        self.learn.open = false;
                    }
                });
            });
            ui.add_space(4.0);
            let search = ui.add(
                egui::TextEdit::singleline(&mut self.learn.query)
                    .hint_text("Chercher dans l'aide")
                    .desired_width(f32::INFINITY),
            );
            if search.changed() {
                self.learn.article = None;
            }
            ui.add_space(8.0);
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| ask = self.learn_list(ui, state));
        });
        match ask {
            Some(Ask::Open(Open::Ai)) => self.open_ai_assistant(),
            Some(Ask::Open(Open::Guide(id))) => self.open_guide(id, state),
            Some(Ask::Open(Open::Example(id))) => {
                let action = ProjectAction::Example(id.to_owned(), state.projects_dir.clone());
                self.request_discard(DiscardAction::Project(action), state);
            }
            Some(Ask::Tutorial(resume)) => {
                let action = ProjectAction::Tutorial(state.projects_dir.clone(), resume);
                self.request_discard(DiscardAction::Project(action), state);
            }
            None => {}
        }
    }

    fn learn_list(&mut self, ui: &mut Ui, state: &EditorState) -> Option<Ask> {
        let mut ask = None;
        if let Some(article) = self.learn.article {
            article_ui(ui, article, true, &mut ask);
            if ui.button("Toute l'aide").clicked() {
                self.learn.article = None;
            }
            return ask;
        }
        if !self.learn.query.trim().is_empty() {
            let found = help::search(&self.learn.query);
            if found.is_empty() {
                ui.label("Rien avec ces mots. Essaie un mot plus simple.");
                ui.hyperlink_to("Page « Ça ne marche pas »", tutorial::HELP_PAGE);
            }
            for (rank, article) in found.into_iter().enumerate() {
                article_ui(ui, article, rank == 0, &mut ask);
            }
            return ask;
        }
        theme::section(ui, "Parcours guidés");
        let done = state.finished_guides();
        for guide in GUIDES {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(guide.title).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if done.contains(guide.id) {
                            ui.label(RichText::new("Fait").color(color::OK).small());
                        } else {
                            let time = format!("{} min", guide.minutes);
                            ui.label(RichText::new(time).color(color::MUTED).small());
                        }
                    });
                });
                ui.label(RichText::new(guide.summary).color(color::MUTED));
                // Un même libellé par bouton gênerait les lecteurs d'écran.
                if ui
                    .button(format!("Commencer « {} »", guide.title))
                    .clicked()
                {
                    ask = Some(Ask::Open(Open::Guide(guide.id)));
                }
            });
        }
        card(ui, |ui| {
            ui.label(RichText::new("Tutoriel complet").strong());
            ui.label(
                RichText::new("Du premier objet au jeu compilé, avec un script. 15 min.")
                    .color(color::MUTED),
            );
            ui.horizontal(|ui| {
                if state.tutorial_resumable() && ui.button("Reprendre le tutoriel").clicked() {
                    ask = Some(Ask::Tutorial(true));
                }
                if ui.button("Commencer le tutoriel").clicked() {
                    ask = Some(Ask::Tutorial(false));
                }
            });
        });
        ui.add_space(10.0);
        theme::section(ui, "Questions fréquentes");
        for article in help::ARTICLES {
            article_ui(ui, article, false, &mut ask);
        }
        ui.add_space(8.0);
        ui.hyperlink_to("Tout le wiki", WIKI);
        ask
    }

    /// Petit « ? » à côté d'un titre : bulle au survol, article au clic.
    pub(super) fn help_bubble(&mut self, ui: &mut Ui, article: &'static Article) {
        if ui
            .add(egui::Button::new(RichText::new("?").color(color::MUTED)).small())
            .on_hover_text(format!("{}\n\n{}", article.title, article.text))
            .clicked()
        {
            self.open_help(article.id);
        }
    }
}

fn side_panel(id: &'static str) -> egui::Panel {
    egui::Panel::right(id)
        .resizable(false)
        .exact_size(320.0)
        .frame(
            egui::Frame::new()
                .fill(color::PANEL)
                .inner_margin(Margin::same(16)),
        )
}

fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(color::PANEL_HEADER)
        .corner_radius(CornerRadius::same(theme::CONTROL_RADIUS))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
    ui.add_space(4.0);
}

fn article_ui(ui: &mut Ui, article: &'static Article, shown: bool, ask: &mut Option<Ask>) {
    egui::CollapsingHeader::new(article.title)
        .id_salt((article.id, shown))
        .default_open(shown)
        .show(ui, |ui| {
            ui.label(article.text);
            if let Some(open) = article.open {
                let clicked = match open {
                    Open::Guide(_) => ui.button("Faire le parcours").clicked(),
                    Open::Example(_) => ui.button("Ouvrir l'exemple").clicked(),
                    Open::Ai => ui.button("Ouvrir l'assistant").clicked(),
                };
                if clicked {
                    *ask = Some(Ask::Open(open));
                }
            }
            if let Some(page) = article.page {
                ui.hyperlink_to("Lire la suite sur le wiki", format!("{WIKI}{page}"));
            }
        });
}

/// Étape du parcours en cours.
fn guide_panel(ui: &mut Ui, state: &mut EditorState) {
    let Some((guide, index)) = state.guide.as_ref().map(|r| (r.guide, r.index)) else {
        return;
    };
    let count = guide.steps.len();
    side_panel("parcours").show(ui, |ui| {
        theme::section(ui, guide.title);
        ui.add(
            egui::ProgressBar::new(index as f32 / count as f32)
                .desired_height(6.0)
                .fill(color::ACCENT),
        );
        ui.add_space(4.0);
        let step = guide.steps.get(index);
        let (title, text) = step.map_or(("Bravo !", guide.end), |s| (s.title, s.text));
        if step.is_some() {
            let place = format!("Étape {} sur {count}", index + 1);
            ui.label(RichText::new(place).color(color::MUTED).small());
        }
        ui.add_space(8.0);
        ui.label(RichText::new(title).size(20.0).strong());
        ui.add_space(6.0);
        ui.label(RichText::new(tutorial::unbroken(text)).size(14.0));
        ui.add_space(12.0);
        if step.is_some_and(|s| s.goal == Goal::AiUsed) {
            card(ui, |ui| {
                ui.label(FIRST_PHRASE);
            });
            if ui.button("Copier la phrase").clicked() {
                ui.ctx().copy_text(FIRST_PHRASE.to_owned());
            }
        }
        if step.is_none() {
            ui.hyperlink_to("Continuer sur le wiki", format!("{WIKI}{}", guide.page));
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            let leave = if step.is_some() {
                ui.button("Quitter le parcours")
            } else {
                theme::accent_button(ui, "Terminer")
            };
            if leave.clicked() {
                state.guide = None;
            }
            if step.is_some() && ui.button("Passer cette étape").clicked() {
                state.skip_guide_step();
            }
        });
    });
}
