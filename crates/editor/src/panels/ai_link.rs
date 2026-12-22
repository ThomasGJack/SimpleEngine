//! Fenêtre « Brancher une IA » : choisir son logiciel, voir ce qui sera écrit et l'accepter,
//! essayer pour de vrai, puis envoyer une première phrase. La logique est dans
//! [`crate::guides`]. Aucun jeton n'est affiché ici, ni écrit dans les réglages des logiciels.

use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use egui::{CornerRadius, Margin, RichText, Stroke, Ui};

use super::EditorUi;
use crate::guides::AiStatus;
use crate::guides::check::{Problem, TRY_TIME, try_link};
use crate::guides::help::WIKI;
use crate::guides::paths::FIRST_PHRASE;
use crate::guides::software::{LinkProgram, Machine, Software, Wiring};
use crate::state::EditorState;
use crate::theme::{self, color};

/// Page du wiki qui dit la même chose que cette fenêtre.
const PAGE: &str = "Connecter-une-IA";
/// Les réglages des logiciels sont relus à cet intervalle.
const REREAD: Duration = Duration::from_secs(2);

/// Un logiciel tel qu'il est sur cet ordinateur.
#[derive(Clone, Copy)]
struct Found {
    software: Software,
    installed: bool,
    wiring: Wiring,
}

/// État de la fenêtre.
#[derive(Default)]
pub(super) struct AiLinkWindow {
    pub(super) open: bool,
    software: Option<Software>,
    agreed: bool,
    found: Option<(Instant, Vec<Found>)>,
    /// Écriture des réglages en cours, puis son résultat.
    writing: Option<Receiver<Result<(), String>>>,
    written: Option<Result<&'static str, String>>,
    /// Essai en cours, puis son résultat.
    trying: Option<Receiver<Result<usize, Problem>>>,
    tried: Option<Result<usize, Problem>>,
    copied: Option<(&'static str, Instant)>,
}

impl AiLinkWindow {
    fn choose(&mut self, software: Option<Software>) {
        self.software = software;
        self.agreed = false;
        self.written = None;
        self.trying = None;
        self.tried = None;
        self.writing = None;
    }

    fn refresh(&mut self, machine: &Machine, program: &LinkProgram) {
        if self
            .found
            .as_ref()
            .is_some_and(|(at, _)| at.elapsed() < REREAD)
        {
            return;
        }
        let found = Software::ALL
            .into_iter()
            .map(|software| Found {
                software,
                installed: software.installed(machine),
                wiring: software.wiring(machine, program),
            })
            .collect();
        self.found = Some((Instant::now(), found));
    }

    fn found(&self, software: Software) -> Option<Found> {
        let (_, all) = self.found.as_ref()?;
        all.iter().find(|f| f.software == software).copied()
    }

    /// Lance l'essai dans un autre fil : l'éditeur doit continuer à répondre.
    fn start_try(&mut self, ctx: &egui::Context, program: &LinkProgram, state: &EditorState) {
        let Some(software) = self.software else {
            return;
        };
        if let Some(problem) = state.ai_blocked() {
            self.tried = Some(Err(problem));
            return;
        }
        let command = software.command(program);
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(try_link(&command, TRY_TIME));
            ctx.request_repaint();
        });
        self.tried = None;
        self.trying = Some(rx);
    }

    fn start_write(&mut self, ctx: &egui::Context, program: &LinkProgram, state: &mut EditorState) {
        let Some(software) = self.software else {
            return;
        };
        if let Err(e) = state.allow_software(software) {
            self.written = Some(Err(e));
            return;
        }
        let (tx, rx) = channel();
        let (ctx, machine, program) = (ctx.clone(), state.machine.clone(), program.clone());
        std::thread::spawn(move || {
            let _ = tx.send(software.connect(&machine, &program));
            ctx.request_repaint();
        });
        self.written = None;
        self.writing = Some(rx);
    }

    /// Récupère ce que les autres fils ont fini.
    fn poll(&mut self, ctx: &egui::Context, program: &LinkProgram, state: &EditorState) {
        if let Some(done) = self.writing.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.writing = None;
            self.found = None;
            let ok = done.is_ok();
            self.written = Some(done.map(|()| "C'est écrit."));
            if ok {
                self.start_try(ctx, program, state);
            }
        }
        if let Some(done) = self.trying.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.trying = None;
            self.tried = Some(done);
        }
    }

    fn copy(&mut self, ui: &Ui, what: &'static str, text: String) {
        ui.ctx().copy_text(text);
        self.copied = Some((what, Instant::now()));
    }

    fn just_copied(&self, what: &str) -> bool {
        self.copied
            .is_some_and(|(w, at)| w == what && at.elapsed() < Duration::from_secs(4))
    }
}

/// Titre d'une étape, avec son numéro.
fn step(ui: &mut Ui, number: usize, title: &str) {
    ui.add_space(12.0);
    ui.label(
        RichText::new(format!("{number}. {title}"))
            .size(16.0)
            .strong(),
    );
    ui.add_space(4.0);
}

/// Texte à copier, sur fond sombre.
fn code(ui: &mut Ui, text: &str) {
    egui::Frame::new()
        .fill(color::viewport())
        .stroke(Stroke::new(1.0, color::border()))
        .corner_radius(CornerRadius::same(theme::CONTROL_RADIUS))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(text).monospace().size(12.0)).wrap());
        });
}

fn muted(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(color::muted()));
}

fn problem_ui(ui: &mut Ui, problem: &Problem) {
    ui.label(
        RichText::new(problem.title())
            .color(color::error())
            .strong(),
    );
    ui.label(problem.advice());
    if let Some(detail) = problem.detail() {
        egui::CollapsingHeader::new("Détail technique")
            .show(ui, |ui| ui.label(RichText::new(detail).monospace().small()));
    }
}

/// Pannes courantes : ce qu'on voit, ce qu'il faut faire. Les mêmes que dans le wiki.
pub const COMMON_PROBLEMS: &[(&str, &str)] = &[
    (
        "Mon IA dit qu'elle ne voit pas SimpleEngine",
        "Le logiciel lit ses réglages à son démarrage. Ferme-le complètement et rouvre-le. Commence \
         ensuite une nouvelle conversation.",
    ),
    (
        "Mon IA dit que l'éditeur est fermé",
        "Ouvre SimpleEngine et un projet, puis redemande. L'IA travaille dans l'éditeur ouvert.",
    ),
    (
        "Mon IA dit que l'accès est refusé",
        "Ce logiciel n'est plus autorisé. Rouvre cette fenêtre, choisis-le et refais le \
         branchement.",
    ),
    (
        "Ça marchait, et plus depuis une mise à jour",
        "SimpleEngine a pu changer de dossier. La liste des logiciels affiche « À refaire » : \
         rebranche-le.",
    ),
    (
        "Mon IA s'arrête ou mélange tout",
        "Demande une seule chose à la fois. Avec une IA qui tourne sur ton ordinateur, choisis un \
         modèle qui sait utiliser des outils et donne-lui plus de contexte.",
    ),
    (
        "Le résultat ne me plaît pas",
        "Dans l'éditeur, Ctrl+Z annule ce que l'IA vient de faire, action par action.",
    ),
];

impl EditorUi {
    /// Ouvre la fenêtre « Brancher une IA ».
    pub fn open_ai_assistant(&mut self) {
        self.ai_link.open = true;
        self.ai_link.found = None;
    }

    pub(super) fn ai_link_window(&mut self, ctx: &egui::Context, state: &mut EditorState) {
        if !self.ai_link.open {
            return;
        }
        let mut open = true;
        let height = (ctx.content_rect().height() - 120.0).max(240.0);
        egui::Window::new("Brancher une IA")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_size([560.0, height])
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(560.0);
                egui::ScrollArea::vertical()
                    .max_height(height)
                    .show(ui, |ui| self.ai_link_ui(ui, state));
            });
        self.ai_link.open &= open;
        // L'attente du logiciel se voit sans bouger la souris.
        ctx.request_repaint_after(Duration::from_millis(500));
    }

    fn ai_link_ui(&mut self, ui: &mut Ui, state: &mut EditorState) {
        let program = match state.link_program() {
            Ok(program) => program,
            Err(e) => {
                problem_ui(ui, &Problem::Launch(e));
                return;
            }
        };
        self.ai_link.poll(ui.ctx(), &program, state);
        self.ai_link.refresh(&state.machine, &program);
        if let Some(problem) = state.ai_blocked() {
            problem_ui(ui, &problem);
            if theme::accent_button(ui, "Autoriser les IA").clicked() {
                state.allow_ai();
            }
            ui.separator();
        }
        match self.ai_link.software {
            None => self.choose_software(ui, state),
            Some(software) => self.wire_software(ui, state, software, &program),
        }
        ui.add_space(12.0);
        ui.separator();
        egui::CollapsingHeader::new("Ça ne marche pas ?").show(ui, |ui| {
            for (title, text) in COMMON_PROBLEMS {
                ui.label(RichText::new(*title).strong());
                ui.label(*text);
                ui.add_space(6.0);
            }
        });
        ui.horizontal(|ui| {
            ui.hyperlink_to("Le même guide sur le wiki", format!("{WIKI}{PAGE}"));
            if ui
                .small_button("Réglages avancés")
                .on_hover_text("Port, permissions de chaque logiciel, accès sans assistant")
                .clicked()
            {
                self.ai_link.open = false;
                self.show_settings = true;
            }
        });
    }

    fn choose_software(&mut self, ui: &mut Ui, state: &EditorState) {
        ui.label(
            "Une IA branchée voit ta scène et la modifie avec toi : tu lui parles, elle place les \
             objets, écrit les scripts et essaie le jeu. Tout ce qu'elle fait s'annule.",
        );
        muted(
            ui,
            "La connexion reste sur ton ordinateur. Ton IA envoie ce qu'elle lit à son service \
             habituel, sauf si elle tourne chez toi.",
        );
        step(ui, 1, "Choisis ton logiciel");
        let mut found = self
            .ai_link
            .found
            .as_ref()
            .map(|(_, all)| all.clone())
            .unwrap_or_default();
        // Ce qui est installé d'abord ; l'ordre d'affichage est gardé dans chaque groupe.
        found.sort_by_key(|f| (f.software == Software::Other, !f.installed));
        for f in found {
            let connected = state.link_status(f.software).is_some_and(|s| s.connected());
            let (text, tint) = match (connected, f.wiring, f.installed) {
                (true, ..) => ("Branché et ouvert", color::ok()),
                (_, Wiring::Done, _) => ("Branché", color::ok()),
                (_, Wiring::Outdated, _) => ("À refaire", color::warn()),
                _ if f.software == Software::Other => ("", color::muted()),
                (_, _, true) => ("Installé", color::text()),
                _ => ("Pas trouvé", color::muted()),
            };
            ui.horizontal(|ui| {
                let button = egui::Button::new(RichText::new(f.software.title()).strong())
                    .min_size(egui::vec2(130.0, 28.0));
                if ui.add(button).clicked() {
                    self.ai_link.choose(Some(f.software));
                }
                ui.label(RichText::new(f.software.summary()).color(color::muted()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(text).color(tint));
                });
            });
        }
        ui.add_space(4.0);
        muted(
            ui,
            "Tu n'en as aucun ? Claude Desktop est le plus simple pour débuter. Installe-le, puis \
             reviens ici.",
        );
    }

    fn wire_software(
        &mut self,
        ui: &mut Ui,
        state: &mut EditorState,
        software: Software,
        program: &LinkProgram,
    ) {
        ui.horizontal(|ui| {
            if ui.button("Changer de logiciel").clicked() {
                self.ai_link.choose(None);
            }
            ui.label(RichText::new(software.title()).size(18.0).strong());
        });
        let found = self.ai_link.found(software);
        let wiring = found.map_or(Wiring::None, |f| f.wiring);

        step(ui, 2, "Accepte le branchement");
        self.wiring_ui(ui, state, software, program, wiring);

        step(ui, 3, "Vérifie que ça marche");
        self.try_ui(ui, state, program);

        step(ui, 4, "Ouvre ton logiciel et parle-lui");
        ui.label(software.after());
        ui.add_space(4.0);
        let status = state.link_status(software);
        match &status {
            Some(s) if s.connected() => {
                ui.label(
                    RichText::new(format!("{} est branché à l'éditeur.", software.title()))
                        .color(color::ok())
                        .strong(),
                );
                if s.calls > 0 {
                    muted(
                        ui,
                        "Il a déjà travaillé dans ton projet. Regarde le Journal IA.",
                    );
                }
            }
            _ => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    muted(ui, "En attente de ton logiciel…");
                });
            }
        }
        ui.add_space(6.0);
        ui.label("Première phrase à lui envoyer :");
        code(ui, FIRST_PHRASE);
        if ui.button("Copier la phrase").clicked() {
            self.ai_link.copy(ui, "phrase", FIRST_PHRASE.to_owned());
        }
        if self.ai_link.just_copied("phrase") {
            ui.label(RichText::new("Copiée. Colle-la dans la conversation.").color(color::ok()));
        }
    }

    fn wiring_ui(
        &mut self,
        ui: &mut Ui,
        state: &mut EditorState,
        software: Software,
        program: &LinkProgram,
        wiring: Wiring,
    ) {
        let snippet = software.snippet(program);
        let writable = software.writable(&state.machine);
        if wiring == Wiring::Done && self.ai_link.writing.is_none() {
            ui.label(RichText::new("Déjà branché.").color(color::ok()).strong());
            if ui
                .button("Débrancher")
                .on_hover_text(
                    "Retire SimpleEngine des réglages de ce logiciel, et son autorisation",
                )
                .clicked()
            {
                let done = state
                    .forbid_software(software)
                    .and_then(|()| software.disconnect(&state.machine));
                self.ai_link.choose(Some(software));
                self.ai_link.found = None;
                self.ai_link.written =
                    Some(done.map(|()| "Débranché. Ce logiciel n'a plus accès."));
            }
        } else {
            if software == Software::ClaudeCode {
                ui.label("Commande que SimpleEngine lancera pour toi :");
            } else if writable {
                ui.label("Texte que SimpleEngine ajoutera aux réglages de ce logiciel :");
            } else {
                ui.label("Texte à coller dans les réglages MCP de ce logiciel :");
            }
            code(ui, &snippet);
            if writable {
                for file in software.files(&state.machine) {
                    muted(ui, &format!("Fichier : {}", file.display()));
                }
                if software != Software::ClaudeCode {
                    muted(
                        ui,
                        "Le reste du fichier ne change pas, et une copie de l'ancien est gardée à \
                         côté.",
                    );
                }
            }
            ui.add_space(4.0);
            let busy = self.ai_link.writing.is_some();
            if writable {
                ui.checkbox(
                    &mut self.ai_link.agreed,
                    format!(
                        "J'accepte ce changement, et que {} modifie mon projet",
                        software.title()
                    ),
                );
            }
            ui.horizontal(|ui| {
                if writable {
                    let ready = self.ai_link.agreed && !busy;
                    ui.add_enabled_ui(ready, |ui| {
                        if theme::accent_button(ui, "Brancher").clicked() {
                            self.ai_link.start_write(ui.ctx(), program, state);
                        }
                    });
                }
                if ui
                    .button("Copier et autoriser")
                    .on_hover_text(
                        "Pour le faire à la main. Autorise aussi ce logiciel à modifier ton projet.",
                    )
                    .clicked()
                {
                    match state.allow_software(software) {
                        Ok(()) => self.ai_link.copy(ui, "réglages", snippet),
                        Err(e) => self.ai_link.written = Some(Err(e)),
                    }
                }
                if busy {
                    ui.spinner();
                }
            });
            if self.ai_link.just_copied("réglages") {
                ui.label(
                    RichText::new(if software == Software::ClaudeCode {
                        "Copiée. Colle-la dans un terminal, puis Entrée."
                    } else {
                        "Copié. Colle-le dans les réglages du logiciel."
                    })
                    .color(color::ok()),
                );
            }
        }
        match &self.ai_link.written {
            Some(Ok(text)) => {
                ui.label(RichText::new(*text).color(color::ok()));
            }
            Some(Err(e)) => {
                ui.label(RichText::new(e).color(color::error()));
            }
            None => {}
        }
    }

    fn try_ui(&mut self, ui: &mut Ui, state: &EditorState, program: &LinkProgram) {
        ui.label(
            "L'essai lance le branchement comme le fera ton logiciel, et pose une vraie question à \
             l'éditeur.",
        );
        if self.ai_link.trying.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Essai en cours…");
            });
        } else if ui.button("Essayer la connexion").clicked() {
            self.ai_link.start_try(ui.ctx(), program, state);
        }
        match &self.ai_link.tried {
            Some(Ok(tools)) => {
                ui.label(
                    RichText::new(format!(
                        "L'éditeur a répondu. Ton IA y trouvera {tools} outils."
                    ))
                    .color(color::ok())
                    .strong(),
                );
            }
            Some(Err(problem)) => problem_ui(ui, problem),
            None => {}
        }
    }

    /// Pastille de la barre du haut : état des IA, un clic ouvre l'assistant.
    pub(super) fn ai_pill(&mut self, ui: &mut Ui, state: &EditorState) {
        // Petite fenêtre : la pastille se réduit au lieu de recouvrir les menus.
        const BESIDE_TEXT: f32 = 44.0;
        let status = state.ai_status();
        let dot = match status {
            AiStatus::Connected(_) => color::ok(),
            AiStatus::Error(_) => color::error(),
            AiStatus::Ready => color::accent(),
            AiStatus::Off => color::muted(),
        };
        let hint = match &status {
            AiStatus::Off => "Aucune IA ne peut entrer. Clique pour changer.".to_owned(),
            AiStatus::Error(e) => e.clone(),
            AiStatus::Ready => "Crée ton jeu en parlant à une IA".to_owned(),
            AiStatus::Connected(names) => format!("Ouvertes : {}", names.join(", ")),
        };
        let label = status.label();
        let whole =
            crate::fx::text_width(ui, &label, &egui::FontId::proportional(12.5)) + BESIDE_TEXT;
        let shown = if whole <= ui.available_width() {
            label.as_str()
        } else {
            "IA"
        };
        let pill = theme::pill(ui, shown, dot)
            .interact(egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        pill.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        if pill.on_hover_text(hint).clicked() {
            self.open_ai_assistant();
        }
    }
}
