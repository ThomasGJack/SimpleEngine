//! Fenêtre « Rapports et statistiques » (phase 226) : deux choix séparés, l'aperçu exact de ce
//! qui partirait, et l'effacement. C'est le seul endroit où ces choix se changent.

use egui::{RichText, Ui};
use se_creator::{ENGINE_ERASE_DAYS, ENGINE_KEEP_DAYS, Preview};

use super::{EditorUi, fx};
use crate::state::EditorState;
use crate::theme::{self, color};

/// État de la fenêtre.
#[derive(Default)]
pub struct ReportsWindow {
    /// Fenêtre ouverte.
    pub open: bool,
    /// Aperçu calculé à l'ouverture et à chaque changement.
    preview: Option<Texts>,
    usage: bool,
}

/// Aperçu prêt à afficher.
struct Texts {
    crashes: String,
    usage: String,
    example: bool,
}

impl Texts {
    fn new(preview: &Preview) -> Self {
        let text = |v: &serde_json::Value| serde_json::to_string_pretty(v).unwrap_or_default();
        Self {
            crashes: preview
                .crashes
                .iter()
                .map(text)
                .collect::<Vec<_>>()
                .join("\n\n"),
            usage: text(&preview.usage),
            example: preview.example,
        }
    }
}

const HINT: &str = "Ce qui n'est jamais envoyé : ton projet, tes scripts, tes échanges avec l'IA, tes mots de passe et tes clés. Les chemins de fichiers, ton nom et celui de tes projets sont effacés avant l'envoi.";

impl ReportsWindow {
    /// Ouvre la fenêtre.
    pub fn show(&mut self) {
        self.open = true;
        self.preview = None;
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut EditorState) {
        let Some(reports) = &mut state.reports else {
            ui.label("Cet éditeur n'envoie rien.");
            return;
        };
        let link = reports.link();
        let preview = self
            .preview
            .get_or_insert_with(|| Texts::new(&link.preview()));
        let (server, consent, sent) = (link.has_server(), link.consent().clone(), link.sent());
        let erasing = link.is_erasing();

        ui.label("Aide l'équipe de SimpleEngine à corriger l'éditeur. Tout est refusé tant que tu n'as rien coché, et l'éditeur marche pareil dans les deux cas.");
        ui.add_space(8.0);
        if !server {
            ui.label(
                RichText::new("La réception n'est pas encore ouverte : rien n'est envoyé, et il n'y a rien à choisir pour l'instant.")
                    .color(color::warn()),
            );
            ui.add_space(8.0);
        }
        let (mut crashes, mut usage) = (consent.crashes, consent.stats);
        let mut changed = false;
        ui.add_enabled_ui(server, |ui| {
            changed |= ui
                .checkbox(&mut crashes, "Plantages et journaux")
                .changed();
            detail(ui, "Quand l'éditeur se ferme tout seul : l'erreur, l'endroit du code du moteur, ta carte graphique et les dernières fonctions utilisées. Envoyé au lancement suivant.");
            changed |= ui.checkbox(&mut usage, "Statistiques d'usage").changed();
            detail(ui, "Fonctions utilisées, durée, images par seconde et matériel. Envoyé à la fermeture.");
        });
        ui.label(RichText::new(HINT).color(color::muted()));
        ui.add_space(10.0);

        theme::section(ui, "Conservation");
        ui.label(format!(
            "Gardé {ENGINE_KEEP_DAYS} jours sur le serveur du projet, puis effacé. À ta demande, tout s'efface aussitôt, et en {ENGINE_ERASE_DAYS} jours au plus dans les sauvegardes de l'hébergeur."
        ));
        let known = consent.any() || !consent.former.is_empty();
        let erase = ui
            .add_enabled(
                server && known && !erasing,
                egui::Button::new("Effacer mes données"),
            )
            .on_hover_text(
                "Retire les deux accords et efface du serveur tout ce qui vient de ce PC",
            )
            .clicked();
        let news = if erasing {
            Some("Effacement en cours…".to_owned())
        } else if let Some(e) = &sent.last_error {
            Some(format!(
                "Pas encore fait, nouvel essai au prochain lancement : {e}"
            ))
        } else if server && consent.asked && !known {
            Some("Rien de ce PC n'est sur le serveur.".to_owned())
        } else {
            None
        };
        if let Some(news) = news {
            ui.label(RichText::new(news).color(color::muted()));
        }
        ui.add_space(10.0);

        theme::section(ui, "Aperçu de ce qui part");
        let kinds = [
            (false, None, "Plantage", "Rapport de plantage"),
            (true, None, "Statistiques", "Statistiques de cette séance"),
        ];
        let mut refresh = false;
        ui.horizontal(|ui| {
            if let Some(kind) = fx::segments(ui, "apercu_rapports", self.usage, &kinds) {
                self.usage = kind;
            }
            refresh = ui.button("Actualiser l'aperçu").clicked();
        });
        ui.label(
            RichText::new(match (self.usage, preview.example) {
                (true, _) => "Le contenu exact, tel qu'il est maintenant. Les chiffres avancent jusqu'à la fermeture.",
                (false, true) => "Aucun plantage n'attend. Voici un exemple, fabriqué avec les vraies données de ce PC.",
                (false, false) => "Le contenu exact des plantages en attente.",
            })
            .color(color::muted()),
        );
        let mut text = if self.usage {
            preview.usage.as_str()
        } else {
            preview.crashes.as_str()
        };
        egui::ScrollArea::vertical()
            .id_salt("apercu")
            .max_height(200.0)
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut text)
                        .code_editor()
                        .desired_width(f32::INFINITY),
                );
            });

        if changed {
            state.answer_reports(crashes, usage);
        }
        if erase && let Some(reports) = &mut state.reports {
            reports.link().ask_erase();
        }
        if changed || erase || refresh {
            self.preview = None;
        }
    }
}

fn detail(ui: &mut Ui, text: &str) {
    ui.indent(text, |ui| {
        ui.label(RichText::new(text).color(color::muted()));
    });
    ui.add_space(6.0);
}

impl EditorUi {
    /// Fenêtre « Rapports et statistiques ».
    pub(super) fn reports_window(&mut self, ctx: &egui::Context, state: &mut EditorState) {
        if !self.reports.open {
            return;
        }
        let mut open = true;
        egui::Window::new("Rapports et statistiques")
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_size([680.0, ctx.content_rect().height() - 60.0])
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(ctx.content_rect().height() - 110.0)
                    .show(ui, |ui| self.reports.ui(ui, state));
            });
        self.reports.open = open;
    }

    /// Question posée une fois sur l'écran d'accueil, sans jamais bloquer.
    pub(super) fn reports_question(&mut self, ui: &mut Ui, state: &mut EditorState) {
        if !state.reports.as_ref().is_some_and(|r| r.should_ask()) {
            return;
        }
        egui::Frame::new()
            .fill(color::panel())
            .corner_radius(theme::CONTROL_RADIUS)
            .inner_margin(12)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Si l'éditeur plante, veux-tu envoyer un rapport à l'équipe ? Il ne contient ni ton nom ni ton projet.");
                    if ui.button("Voir et choisir…").clicked() {
                        self.reports.show();
                    }
                    if ui.button("Non merci").clicked() {
                        state.answer_reports(false, false);
                    }
                });
            });
        ui.add_space(18.0);
    }
}
