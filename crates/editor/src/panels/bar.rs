//! Barre de menus, barre d'outils, barre d'état et réglages d'affichage.

use se_ecs::RenderQuality;

use egui::{Id, Rect, RichText, Sense, Ui, Vec2, pos2, vec2};

use super::{DiscardAction, EditorUi, ProjectAction, scene2d, tutorial};
use crate::fx::{self, Toast, ToastKind};
use crate::game_mouse::FREE_KEY;
use crate::icons::{self, Icon};
use crate::palette::{GizmoTool, PaletteAction, TABS};
use crate::play_place::PlayPlace;
use crate::prefs::{Look, Prefs, ZOOM};
use crate::quality;
use crate::state::{EditorState, PlayMode, Severity};
use crate::theme::{self, color};
use crate::tutorial::Target;

/// Mémoire d'egui : largeur des boutons de la barre d'outils à partir de « Jouer ».
const TOOLBAR_AFTER: &str = "largeur_barre_lecture";

fn tool_icon(tool: GizmoTool) -> Icon {
    match tool {
        GizmoTool::Select => Icon::Select,
        GizmoTool::Move => Icon::Move,
        GizmoTool::Rotate => Icon::Rotate,
        GizmoTool::Scale => Icon::Scale,
    }
}

/// Une réussite que la personne attendait : elle mérite un message à l'écran.
fn celebrated(text: &str) -> bool {
    ["scène sauvegardée", "build terminé", "projet mis à jour"]
        .iter()
        .any(|start| text.starts_with(start))
}

/// Première lettre en majuscule, chemins complets réduits au nom du fichier.
fn toast_text(text: &str) -> String {
    let text = text.lines().next().unwrap_or_default();
    let short = match text.split_once(" : ") {
        Some((what, path)) if std::path::Path::new(path).is_absolute() => {
            let name = std::path::Path::new(path).file_stem();
            format!(
                "{what} : {}",
                name.map(|n| n.to_string_lossy()).unwrap_or_default()
            )
        }
        _ => text.chars().take(180).collect(),
    };
    let mut chars = short.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

impl EditorUi {
    /// Préférences d'affichage : lues au premier passage, suivies à chaque image.
    pub(super) fn follow_prefs(&mut self, ctx: &egui::Context, state: &mut EditorState) {
        if !self.prefs_loaded {
            self.prefs_loaded = true;
            self.prefs = Prefs::load(&Prefs::file(&state.recent_file));
            ctx.set_zoom_factor(self.prefs.zoom);
            if self.prefs.simple {
                self.dock = super::simple_layout();
                // Panneaux déjà détachés au démarrage (`--detach`).
                for tab in &self.os_windows {
                    if let Some(path) = self.dock.find_tab(tab) {
                        let _ = self.dock.remove_tab(path);
                    }
                }
            }
        }
        theme::follow(ctx, &self.prefs);
        // Choisie ici, ou par l'IA.
        let quality = state.quality();
        let play_place = state.play_place();
        if self.prefs.quality != quality || self.prefs.play_place != play_place {
            let new = Prefs {
                quality,
                play_place,
                ..self.prefs.clone()
            };
            self.change_prefs(ctx, state, new);
        }
    }

    pub(super) fn change_prefs(
        &mut self,
        ctx: &egui::Context,
        state: &mut EditorState,
        new: Prefs,
    ) {
        if new.simple != self.prefs.simple {
            self.dock = super::layout(new.simple);
            self.dock_width = 0.0;
        }
        if (new.zoom - self.prefs.zoom).abs() > f32::EPSILON {
            ctx.set_zoom_factor(new.zoom);
        }
        self.prefs = new;
        if let Err(e) = self.prefs.save(&Prefs::file(&state.recent_file)) {
            state.say(Severity::Warn, e);
        }
    }

    /// Les nouveaux avertissements, erreurs et réussites de la console passent à l'écran.
    pub(super) fn follow_messages(&mut self, ctx: &egui::Context, state: &EditorState) {
        let new = state.said.saturating_sub(self.seen_said) as usize;
        self.seen_said = state.said;
        let now = ctx.input(|i| i.time);
        for line in state.console.iter().rev().take(new.min(4)).rev() {
            let (kind, icon) = match line.severity {
                Severity::Error => (ToastKind::Error, Icon::Warning),
                Severity::Warn => (ToastKind::Warn, Icon::Info),
                Severity::Info if celebrated(&line.text) => (ToastKind::Ok, Icon::Check),
                Severity::Info => continue,
            };
            let text = toast_text(&line.text);
            // Une erreur qui revient à chaque image ne remplit pas l'écran.
            if let Some(same) = self.toasts.iter_mut().find(|t| t.text == text) {
                same.born = same.born.max(now - 0.4);
                continue;
            }
            self.toasts.push(Toast {
                text,
                icon,
                kind,
                born: now,
            });
        }
    }

    pub(super) fn menubar(&mut self, ui: &mut Ui, state: &mut EditorState) {
        egui::MenuBar::new().ui(ui, |ui| {
            if fx::icon_button(ui, Icon::Home, "Accueil").clicked() {
                self.welcome.show();
            }
            let project = state.project.as_ref().map(|p| p.settings.name.clone());
            let project = project.unwrap_or_else(|| "SimpleEngine".to_owned());
            // Un long nom de jeu ne pousse pas les menus hors de la fenêtre.
            let room = (ui.max_rect().width() - 700.0).clamp(80.0, 320.0);
            let title = fx::short_text(
                ui.painter(),
                &project,
                theme::bold(15.0),
                color::accent(),
                room,
            );
            let shortened = title.elided;
            let title = ui.label(title);
            if shortened {
                title.on_hover_text(project);
            }
            if state.has_unsaved_changes() {
                let (rect, dot) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                ui.painter()
                    .circle_filled(rect.center(), 3.5, color::accent());
                dot.on_hover_text("Des modifications ne sont pas encore enregistrées (Ctrl+S)");
            }
            ui.add_space(4.0);
            self.file_menu(ui, state);
            self.edit_menu(ui, state);
            self.view_menu(ui, state);
            self.window_menu(ui, state);
            self.help_menu(ui, state);
            ui.menu_button("Paramètres", |ui| {
                if ui.button("Affichage…").clicked() {
                    self.show_display = true;
                    ui.close();
                }
                if ui.button("IA (MCP)…").clicked() {
                    self.show_settings = true;
                    ui.close();
                }
                if ui.button("Rapports et statistiques…").clicked() {
                    self.reports.show();
                    ui.close();
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let light = self.prefs.light(ui.ctx());
                let (icon, label) = if light {
                    (Icon::Moon, "Passer au thème sombre")
                } else {
                    (Icon::Sun, "Passer au thème clair")
                };
                if fx::icon_button(ui, icon, label).clicked() {
                    let look = if light { Look::Dark } else { Look::Light };
                    let ctx = ui.ctx().clone();
                    self.change_prefs(
                        &ctx,
                        state,
                        Prefs {
                            look,
                            ..self.prefs.clone()
                        },
                    );
                }
                let simple = self.prefs.simple;
                if let Some(simple) = fx::segments(
                    ui,
                    "simple_complet",
                    simple,
                    &[
                        (
                            true,
                            None,
                            "Simple",
                            "L'essentiel, en plus grand : idéal pour commencer",
                        ),
                        (
                            false,
                            None,
                            "Complet",
                            "Tous les panneaux et tous les réglages",
                        ),
                    ],
                ) {
                    let ctx = ui.ctx().clone();
                    self.change_prefs(
                        &ctx,
                        state,
                        Prefs {
                            simple,
                            ..self.prefs.clone()
                        },
                    );
                }
                self.ai_pill(ui, state);
            });
        });
    }

    fn file_menu(&mut self, ui: &mut Ui, state: &mut EditorState) {
        let file = ui.menu_button("Fichier", |ui| {
            if ui.button("Nouveau projet ou ouvrir…").clicked() {
                self.welcome.show();
                ui.close();
            }
            ui.separator();
            if ui.button("Nouvelle scène…").clicked() {
                self.request_discard(DiscardAction::NewScene, state);
                ui.close();
            }
            if ui.button("Enregistrer          Ctrl+S").clicked() {
                self.save(state);
                ui.close();
            }
            if ui.button("Mettre à jour le projet…").clicked() {
                self.compat.show(state);
                ui.close();
            }
            let solo = state
                .project
                .as_ref()
                .is_some_and(|p| p.settings.multiplayer.is_none());
            if ui
                .add_enabled(solo, egui::Button::new("Rendre jouable à plusieurs"))
                .on_hover_text(
                    "Prépare la partie en ligne à partir de la scène ouverte : le jeu en solo \
                     ne change pas, et Ctrl+Z annule tout",
                )
                .on_disabled_hover_text("Pour un jeu en solo ouvert dans l'éditeur")
                .clicked()
            {
                ui.close();
                self.make_multiplayer(state);
            }
            if ui
                .add_enabled(
                    state.project.is_some() && state.scene_path.is_some(),
                    egui::Button::new("Définir comme scène de départ"),
                )
                .on_hover_text("Le jeu s'ouvre sur la scène affichée")
                .clicked()
            {
                if let Err(e) = state.set_start_scene(None) {
                    state.say(Severity::Error, e);
                }
                ui.close();
            }
            if ui.button("Ouvrir le dossier du jeu").clicked() {
                state.open_built_folder();
                ui.close();
            }
            if ui
                .button("Joueurs et plantages…")
                .on_hover_text(
                    "Joueurs, niveau où ils abandonnent, images par seconde, plantages réunis",
                )
                .clicked()
            {
                self.players.open(state);
                ui.close();
            }
            if ui
                .button("Serveur d'équipe…")
                .on_hover_text("Les projets partagés avec ton équipe, sur ton propre serveur")
                .clicked()
            {
                self.team.open = true;
                ui.close();
            }
            if state.team.live.board.is_some()
                && ui
                    .button("Qui fait quoi…")
                    .on_hover_text(
                        "Qui travaille sur quoi dans le projet partagé, et ce qui est réservé",
                    )
                    .clicked()
            {
                self.team.work.open = true;
                ui.close();
            }
            if state.team.live.board.is_some()
                && ui
                    .button("Serveurs de test…")
                    .on_hover_text("Lancer le jeu sur le serveur d'équipe et y jouer ensemble")
                    .clicked()
            {
                self.team.trials.open = true;
                ui.close();
            }
            if (state.team.live.board.is_some() || state.team.bugs.away.is_some())
                && ui
                    .button("Bugs signalés…")
                    .on_hover_text(
                        "Ce que les testeurs ont signalé, au bon endroit et dans la bonne version",
                    )
                    .clicked()
            {
                self.team.bugs.open = true;
                ui.close();
            }
            if ui.button("Collaboration…").clicked() {
                self.collab.open = true;
                ui.close();
            }
            ui.label(
                RichText::new("Ouvrir une scène : double-clic dans Fichiers")
                    .color(color::muted())
                    .small(),
            );
        });
        tutorial::spotlight(ui.ctx(), state, Target::File, &file.response);
    }

    fn edit_menu(&mut self, ui: &mut Ui, state: &mut EditorState) {
        ui.menu_button("Édition", |ui| {
            if ui.button("Annuler        Ctrl+Z").clicked() {
                state.undo();
                ui.close();
            }
            if ui.button("Rétablir        Ctrl+Y").clicked() {
                state.redo();
                ui.close();
            }
            if ui.button("Supprimer l'objet   Suppr").clicked() {
                state.delete_selected();
                ui.close();
            }
            if ui.button("Dupliquer l'objet   Ctrl+D").clicked() {
                state.duplicate_selected();
                ui.close();
            }
        });
    }

    fn view_menu(&mut self, ui: &mut Ui, state: &mut EditorState) {
        ui.menu_button("Affichage", |ui| {
            if ui.button("Aller à l'objet choisi   F").clicked() {
                self.run(PaletteAction::FrameSelection, state);
                ui.close();
            }
            if ui.button("Cadrer la scène        Maj+F").clicked() {
                self.want_frame_all = true;
                ui.close();
            }
            if ui.button("Montrer les collisions   F9").clicked() {
                self.run(PaletteAction::Collisions, state);
                ui.close();
            }
            if ui.button("Montrer le détail des simulations").clicked() {
                self.run(PaletteAction::DetailZones, state);
                ui.close();
            }
            let hint = "Un clic dans la vue 3D donne la lumière reçue à cet endroit, en lux";
            if ui.button("Luxmètre").on_hover_text(hint).clicked() {
                self.run(PaletteAction::LightMeter, state);
                ui.close();
            }
            let (label, hint) = if state.light_bake_progress().is_some() {
                (
                    "Arrêter le calcul de la lumière",
                    "Le décor garde sa lumière d'avant",
                )
            } else {
                (
                    "Précalculer la lumière du décor",
                    "Calcule une fois la lumière de ce qui ne bouge pas : le jeu la lit ensuite presque gratuitement sur les petits PC, les téléphones et dans le navigateur",
                )
            };
            if ui.button(label).on_hover_text(hint).clicked() {
                self.run(PaletteAction::LightBake, state);
                ui.close();
            }
            let hint = "Fige une caméra et se promène autour : ce qu'elle ne fait pas dessiner est coloré ou retiré";
            let sort = ui.button("Montrer ce que le moteur dessine");
            if sort.on_hover_text(hint).clicked() {
                self.run(PaletteAction::SortView, state);
                ui.close();
            }
            if ui.button("Qualité de l'image").clicked() {
                self.run(PaletteAction::Quality, state);
                ui.close();
            }
            let shot = format!("Capture d'écran   {}", self.prefs.shot.shortcut);
            if ui.button(shot).clicked() {
                self.run(PaletteAction::Shot, state);
                ui.close();
            }
            if ui.button("Réglages des captures d'écran").clicked() {
                self.run(PaletteAction::ShotSettings, state);
                ui.close();
            }
            if ui.button("Montrer la charge des roues   F4").clicked() {
                self.run(PaletteAction::WheelLoads, state);
                ui.close();
            }
            if ui.button("Réinitialiser la disposition").clicked() {
                self.run(PaletteAction::ResetLayout, state);
                ui.close();
            }
            if ui.button("Thème, taille et animations…").clicked() {
                self.show_display = true;
                ui.close();
            }
        });
    }

    fn window_menu(&mut self, ui: &mut Ui, state: &mut EditorState) {
        ui.menu_button("Fenêtre", |ui| {
            for (i, tab) in TABS.iter().enumerate() {
                if ui
                    .add(egui::Button::new(tab.title()).shortcut_text(format!("Ctrl+{}", i + 1)))
                    .clicked()
                {
                    self.focus_tab(*tab);
                    ui.close();
                }
            }
            ui.separator();
            ui.menu_button("Autres panneaux", |ui| {
                for tab in crate::palette::EXTRA_TABS {
                    if ui.add(egui::Button::new(tab.title())).clicked() {
                        self.focus_tab(tab);
                        ui.close();
                    }
                }
            });
            ui.menu_button("Détacher dans une fenêtre", |ui| {
                for tab in TABS {
                    if ui.add(egui::Button::new(tab.title())).clicked() {
                        self.run(PaletteAction::Detach(tab), state);
                        ui.close();
                    }
                }
            });
        });
    }

    fn help_menu(&mut self, ui: &mut Ui, state: &mut EditorState) {
        let help = ui.menu_button("Aide", |ui| {
            let parent = state.projects_dir.clone();
            if ui.button("Brancher une IA…").clicked() {
                self.open_ai_assistant();
                ui.close();
            }
            if ui.button("Apprendre et chercher de l'aide").clicked() {
                self.open_learn();
                ui.close();
            }
            ui.separator();
            if state.tutorial.is_none()
                && state.tutorial_resumable()
                && ui.button("Reprendre le tutoriel").clicked()
            {
                let action = ProjectAction::Tutorial(parent.clone(), true);
                self.request_discard(DiscardAction::Project(action), state);
                ui.close();
            }
            if ui.button("Commencer le tutoriel").clicked() {
                let action = ProjectAction::Tutorial(parent, false);
                self.request_discard(DiscardAction::Project(action), state);
                ui.close();
            }
            ui.hyperlink_to("Ça ne marche pas", tutorial::HELP_PAGE);
            ui.separator();
            if ui.button("Palette de commandes   Ctrl+K").clicked() {
                self.palette.open_with("");
                ui.close();
            }
            if ui.button("Raccourcis clavier   F1").clicked() {
                self.show_shortcuts = true;
                ui.close();
            }
        });
        tutorial::spotlight(ui.ctx(), state, Target::Help, &help.response);
    }

    pub(super) fn toolbar(&mut self, ui: &mut Ui, state: &mut EditorState) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let undo_hint = state.history.next_undo_source().map_or_else(
                || "Rien à annuler".into(),
                |s| format!("Annuler ({s}), Ctrl+Z"),
            );
            ui.add_enabled_ui(state.history.undo_len() > 0, |ui| {
                let undo = fx::icon_button(ui, Icon::Undo, "Annuler").on_hover_text(undo_hint);
                tutorial::spotlight(ui.ctx(), state, Target::Undo, &undo);
                if undo.clicked() {
                    state.undo();
                }
            });
            ui.add_enabled_ui(state.history.redo_len() > 0, |ui| {
                if fx::icon_button(ui, Icon::Redo, "Rétablir").clicked() {
                    state.redo();
                }
            });
            let hints = GizmoTool::ALL.map(|t| format!("Outil {} ({})", t.label(), t.key()));
            let choices: Vec<_> = GizmoTool::ALL
                .iter()
                .zip(&hints)
                .map(|(t, hint)| (*t, Some(tool_icon(*t)), t.label(), hint.as_str()))
                .collect();
            if let Some(tool) = fx::segments(ui, "outils", self.tool, &choices) {
                self.tool = tool;
            }
            scene2d::snap_menu(ui, state);
            let after = ui.data(|d| d.get_temp::<f32>(Id::unique(TOOLBAR_AFTER)));
            // Petite fenêtre : la recherche se réduit à sa loupe, « Exporter » reste visible.
            let whole = SEARCH_WIDTH + after.unwrap_or(0.0) + 24.0;
            let tight = ui.available_width() < whole;
            let search = if tight {
                fx::icon_button(ui, Icon::Search, "Chercher une commande")
                    .on_hover_text("Commandes, objets, panneaux et fichiers (Ctrl+K)")
            } else {
                search_button(ui)
            };
            if search.clicked() {
                self.palette.open_with("");
            }
            // Lecture au milieu, sans pousser les derniers boutons hors de la fenêtre.
            let width = ui.available_width();
            let left = ui.cursor().left() - ui.max_rect().left();
            let middle = ui.max_rect().width() / 2.0 - left - 60.0;
            let gap = middle.min(width - after.unwrap_or(width) - 12.0);
            ui.add_space(gap.max(0.0));
            let start = ui.cursor().left();
            self.play_buttons(ui, state, width < 420.0);
            self.quality_menu(ui, state, tight);
            self.shots_menu(ui, state);
            self.export_menu(ui, state);
            let used = ui.min_rect().right() - start;
            if after != Some(used) {
                ui.data_mut(|d| d.insert_temp(Id::unique(TOOLBAR_AFTER), used));
                ui.ctx().request_repaint();
            }
        });
    }

    /// `tight` : les boutons de la partie à plusieurs se réduisent à leur icône, et seuls ceux qui
    /// servent à cet instant s'affichent.
    fn play_buttons(&mut self, ui: &mut Ui, state: &mut EditorState, tight: bool) {
        let people = |ui: &mut Ui, label: &str| {
            if tight {
                fx::icon_button(ui, Icon::People, label)
            } else {
                fx::icon_text_button(ui, Icon::People, label)
            }
        };
        let mode = state.mode();
        let playing = mode == PlayMode::Playing;
        let label = match mode {
            PlayMode::Edit => "Jouer",
            PlayMode::Playing => "En cours…",
            PlayMode::Paused => "Reprendre",
        };
        // Même largeur dans les trois cas : « Arrêter » ne fuit pas sous la souris au lancement.
        let others: &[&str] = if tight {
            &[]
        } else {
            &["Jouer", "En cours…", "Reprendre"]
        };
        let play = fx::steady_button(ui, Some(Icon::Play), label, others);
        tutorial::spotlight(ui.ctx(), state, Target::Play, &play);
        let hint = match state.play_place() {
            PlayPlace::Here => "Lancer le jeu ici même (F5)",
            PlayPlace::Beside => "Lancer le jeu à côté de la scène (F5)",
            PlayPlace::Window => "Lancer le jeu dans sa fenêtre (F5)",
        };
        if !playing && play.on_hover_text(hint).clicked() {
            self.play(state);
        }
        // Petite fenêtre : où jouer se choisit avant la partie, et la pause ne sert que pendant.
        if !tight || mode == PlayMode::Edit {
            self.play_place_menu(ui, state);
        }
        if !tight || mode != PlayMode::Edit {
            ui.add_enabled_ui(playing, |ui| {
                if fx::icon_button(ui, Icon::Pause, "Pause").clicked() {
                    state.pause();
                }
            });
        }
        ui.add_enabled_ui(mode != PlayMode::Edit, |ui| {
            let stop = fx::icon_button(ui, Icon::Stop, "Arrêter")
                .on_hover_text("La scène revient comme avant « Jouer »");
            tutorial::spotlight(ui.ctx(), state, Target::Stop, &stop);
            if stop.clicked() {
                state.stop();
            }
        });
        if !self.prefs.simple || mode == PlayMode::Paused {
            let step = fx::icon_button(ui, Icon::Step, "Un pas");
            if step.on_hover_text("Avance d'un tick (50 ms)").clicked() {
                self.step(state);
            }
        }
        let online = state
            .project
            .as_ref()
            .is_some_and(|p| p.settings.multiplayer.is_some());
        if state.multiplayer_running() {
            let stop = people(ui, "Arrêter la partie")
                .on_hover_text("Ferme les fenêtres de jeu et le serveur local");
            tutorial::spotlight(ui.ctx(), state, Target::Together, &stop);
            if stop.clicked() {
                state.stop_multiplayer();
            }
        } else if online {
            let together = people(ui, "Jouer à plusieurs").on_hover_text(
                "Enregistre la scène, lance le serveur sur cet ordinateur et ouvre deux \
                     fenêtres de jeu",
            );
            tutorial::spotlight(ui.ctx(), state, Target::Together, &together);
            if together.clicked() {
                self.play_multiplayer(state);
            }
        }
    }

    /// Qualité de la vue de la scène et de l'essai. Le bouton montre celle du moment ; `tight` :
    /// l'icône seule.
    fn quality_menu(&mut self, ui: &mut Ui, state: &mut EditorState, tight: bool) {
        let mut quality = state.quality();
        let now = if state.mode() == PlayMode::Edit {
            quality.scene
        } else {
            quality.play
        };
        const NAME: &str = "Qualité de l'image";
        let button = if tight || now.is_none() {
            fx::icon_button(ui, Icon::Sliders, NAME)
        } else {
            let label = format!("Qualité : {}", quality::label(now).to_lowercase());
            fx::icon_text_button(ui, Icon::Sliders, &label).on_hover_text(NAME)
        };
        let popup = egui::Popup::menu(&button)
            .id(Id::unique("qualite_image"))
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let popup = if std::mem::take(&mut self.want_quality) {
            popup.open_memory(egui::SetOpenCommand::Bool(true))
        } else {
            popup
        };
        popup.show(|ui| {
            let choices = quality::CHOICES.map(|(value, _, label)| {
                let hint = match value {
                    None => "La qualité réglée dans le jeu",
                    Some(RenderQuality::Low) => "La plus fluide : ombres et reflets simples",
                    Some(RenderQuality::Ultra) => {
                        "La plus belle, pour une carte graphique puissante"
                    }
                    Some(_) => "Entre fluidité et beauté",
                };
                (value, None, label, hint)
            });
            theme::section(ui, "Vue de la scène");
            if let Some(new) = fx::segments(ui, "qualite_scene", quality.scene, &choices) {
                quality.scene = new;
            }
            ui.add_space(8.0);
            theme::section(ui, "Pendant « Jouer »");
            if let Some(new) = fx::segments(ui, "qualite_essai", quality.play, &choices) {
                quality.play = new;
            }
            ui.add_space(8.0);
            theme::section(ui, "Régler pour cet ordinateur");
            tune_controls(ui, state);
            ui.add_space(8.0);
            let muted = |text: &str| RichText::new(text).color(color::muted()).small();
            ui.label(muted("Faible : l'éditeur est le plus fluide."));
            ui.label(muted(
                "Sur cet ordinateur seulement : le jeu exporté garde sa qualité.",
            ));
        });
        if quality != state.quality() {
            state.set_quality(quality);
        }
    }

    fn export_menu(&mut self, ui: &mut Ui, state: &mut EditorState) {
        let building = state.build_running();
        let deploying = state
            .deploy_status()
            .is_some_and(|s| s.phase == se_deploy::DeployPhase::Running);
        let label = if building {
            "Export en cours…"
        } else if deploying {
            "Mise en ligne…"
        } else {
            "Exporter"
        };
        let menu = ui.menu_button(label, |ui| {
            ui.set_min_width(230.0);
            if ui
                .button("Publier…")
                .on_hover_text(
                    "Un lien qui ouvre le jeu dans un navigateur, sans rien installer. Le jeu est \
                     vérifié d'abord ; rien ne part sans ton accord",
                )
                .clicked()
            {
                self.code.save_if_dirty(state);
                self.publish.open(state);
                ui.close();
            }
            if ui
                .button("Tester mon jeu")
                .on_hover_text("L'IA joue seule à ton jeu et liste ce qui ne va pas")
                .clicked()
            {
                self.run(PaletteAction::TestGame, state);
                ui.close();
            }
            ui.separator();
            let game = ui
                .add_enabled(!building, egui::Button::new("Jeu pour ordinateur"))
                .on_hover_text(
                    "Le jeu seul, sans l'éditeur, dans le dossier dist/. Le résultat s'affiche \
                     dans Messages (Ctrl+B)",
                );
            tutorial::spotlight(ui.ctx(), state, Target::Build, &game);
            if game.clicked() {
                self.export(state, EditorState::build);
                ui.close();
            }
            if ui
                .add_enabled(!building, egui::Button::new("Jeu pour navigateur"))
                .on_hover_text(
                    "Version navigateur (WebGPU, WebGL2 en secours) dans dist/web : \
                     index.html + client wasm, à servir en HTTP ; les joueurs navigateur \
                     rejoignent un serveur dont la section [web] est ouverte",
                )
                .clicked()
            {
                self.export(state, EditorState::build_web);
                ui.close();
            }
            if ui
                .add_enabled(!building, egui::Button::new("Jeu pour Android"))
                .on_hover_text(
                    "Application pour téléphone et tablette : un fichier .apk signé dans \
                     dist/android, à ouvrir sur le téléphone pour l'installer. Commandes \
                     tactiles : assets/touch.toml, sinon les boutons de manette du jeu",
                )
                .clicked()
            {
                self.export(state, EditorState::build_android);
                ui.close();
            }
            ui.separator();
            if ui
                .button("Mettre le serveur en ligne…")
                .on_hover_text(
                    "Installe le serveur de jeu (Docker local ou distant, SSH + systemd) selon \
                     la cible .sedeploy du projet ; étapes et journal dans la fenêtre",
                )
                .clicked()
            {
                self.deploy.open();
                ui.close();
            }
        });
        if building || deploying {
            ui.spinner();
        }
        tutorial::spotlight(ui.ctx(), state, Target::Build, &menu.response);
    }

    pub(super) fn statusbar(&mut self, ui: &mut Ui, state: &mut EditorState) {
        ui.horizontal(|ui| {
            let info = |t: String| RichText::new(t).color(color::muted()).size(12.0);
            let scene = state.scene_path.as_ref().map_or_else(
                || "scène sans titre".into(),
                |p| {
                    let p = p.strip_prefix(&state.assets_root).unwrap_or(p);
                    p.display().to_string()
                },
            );
            icons::show(ui, Icon::Film, 14.0, color::muted());
            ui.label(info(scene));
            ui.separator();
            let count = state.known_outline().rows().len();
            ui.label(info(se_command::count(count, "objet")));
            ui.separator();
            let (mode, ink) = match state.mode() {
                PlayMode::Edit => ("édition", color::muted()),
                PlayMode::Playing => ("le jeu tourne", color::accent()),
                PlayMode::Paused => ("en pause", color::warn()),
            };
            ui.label(RichText::new(mode).size(12.0).color(ink));
            if self.game_focus && state.mode() == PlayMode::Playing {
                let text = if self.game_mouse.captured() {
                    format!("· la souris est au jeu, {FREE_KEY} la reprend")
                } else {
                    "· le clavier va au jeu".to_owned()
                };
                ui.label(RichText::new(text).color(color::accent()).size(12.0));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(info(format!("{:.0} images/s", self.fps)));
                if !self.prefs.simple {
                    ui.separator();
                    ui.label(info(format!("tick {}", state.engine.tick_count())));
                }
            });
        });
    }

    /// Fenêtre « Affichage » : thème, simple ou complet, taille, animations.
    pub(super) fn display_window(&mut self, ctx: &egui::Context, state: &mut EditorState) {
        let mut open = true;
        let mut new = self.prefs.clone();
        // Ctrl + et Ctrl - changent aussi la taille.
        new.zoom = ctx.zoom_factor();
        egui::Window::new("Paramètres d'affichage")
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(420.0)
            .show(ctx, |ui| display_ui(ui, &mut new));
        self.show_display = open;
        if new != self.prefs {
            self.change_prefs(ctx, state, new);
        }
    }
}

/// Réglages d'affichage, dans la fenêtre comme sur l'accueil.
pub(super) fn display_ui(ui: &mut Ui, prefs: &mut Prefs) {
    theme::section(ui, "Thème");
    let looks = Look::ALL.map(|(look, label)| (look, None, label, label));
    if let Some(look) = fx::segments(ui, "theme", prefs.look, &looks) {
        prefs.look = look;
    }
    ui.add_space(10.0);
    theme::section(ui, "Affichage");
    let sizes = [
        (true, None, "Simple", "L'essentiel, en plus grand"),
        (
            false,
            None,
            "Complet",
            "Tous les panneaux et tous les réglages",
        ),
    ];
    if let Some(simple) = fx::segments(ui, "affichage", prefs.simple, &sizes) {
        prefs.simple = simple;
    }
    ui.label(
        RichText::new("Simple montre l'essentiel en plus grand. Complet ouvre tous les panneaux.")
            .color(color::muted()),
    );
    ui.add_space(10.0);
    theme::section(ui, "Taille de l'interface");
    let mut percent = (prefs.zoom * 100.0).round();
    let range = ZOOM.start() * 100.0..=ZOOM.end() * 100.0;
    let slider = ui.add(
        egui::Slider::new(&mut percent, range)
            .step_by(10.0)
            .suffix(" %"),
    );
    // Appliquée au relâchement : l'interface ne grossit pas sous la souris.
    let id = slider.id.with("voulu");
    if slider.dragged() {
        ui.data_mut(|d| d.insert_temp(id, percent));
    } else if slider.drag_stopped() {
        prefs.zoom = ui.data(|d| d.get_temp(id)).unwrap_or(percent) / 100.0;
    } else if slider.changed() {
        prefs.zoom = percent / 100.0;
    }
    ui.add_space(10.0);
    theme::section(ui, "Effets");
    ui.checkbox(&mut prefs.motion, "Animations et effets");
}

/// Largeur du faux champ de recherche.
const SEARCH_WIDTH: f32 = 190.0;

/// Faux champ de recherche qui ouvre la palette.
fn search_button(ui: &mut Ui) -> egui::Response {
    let height = ui.spacing().interact_size.y + 6.0;
    let (rect, response) = ui.allocate_exact_size(vec2(SEARCH_WIDTH, height), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, "Chercher une commande")
    });
    let hover = ui.ctx().animate_bool_responsive(
        response.id.with("survol"),
        response.hovered() || response.has_focus(),
    );
    let painter = ui.painter();
    painter.rect(
        rect,
        theme::CONTROL_RADIUS,
        color::viewport(),
        egui::Stroke::new(1.0, color::border().lerp_to_gamma(color::accent(), hover)),
        egui::StrokeKind::Inside,
    );
    let icon = Rect::from_center_size(rect.left_center() + vec2(18.0, 0.0), Vec2::splat(15.0));
    let ink = color::muted().lerp_to_gamma(color::text(), hover);
    icons::paint(painter, icon, Icon::Search, ink);
    painter.text(
        rect.left_center() + vec2(33.0, 0.0),
        egui::Align2::LEFT_CENTER,
        "Chercher",
        egui::FontId::proportional(13.5),
        ink,
    );
    fx::key_cap(painter, pos2(rect.right() - 8.0, rect.center().y), "Ctrl K");
    response.on_hover_text("Commandes, objets, panneaux et fichiers")
}

/// Phase 175 : lance le réglage automatique, montre son avancement puis son résultat.
fn tune_controls(ui: &mut Ui, state: &mut EditorState) {
    let muted = |text: String| RichText::new(text).color(color::muted()).small();
    let world = &mut state.engine.world;
    let mut tune = world.get_resource_or_insert_with(se_ecs::AutoTune::default);
    if tune.busy() {
        let progress = tune.running.clone().unwrap_or_default();
        ui.add(egui::ProgressBar::new(progress.done).show_percentage());
        if ui.button("Arrêter le réglage").clicked() {
            tune.stop = true;
        }
        ui.ctx().request_repaint();
        return;
    }
    ui.horizontal(|ui| {
        for fps in [30.0, 60.0, 120.0] {
            let button = ui.button(format!("{fps:.0} images/s")).on_hover_text(
                "Essaie chaque réglage sur la scène ouverte et garde la plus belle image qui \
                 tient cette cadence. Une minute et demie environ",
            );
            if button.clicked() {
                // Une demande refusée laisse son explication dans le résultat.
                let asked = tune.ask(se_ecs::TuneRequest {
                    fps,
                    ..se_ecs::TuneRequest::default()
                });
                if let Err(e) = asked {
                    tune.report = Some(Err(e));
                }
            }
        }
    });
    match &tune.report {
        Some(Ok(report)) => {
            for line in client::auto_tune::lines(report) {
                ui.label(muted(line));
            }
            if ui
                .button("Oublier ces réglages")
                .on_hover_text("Le jeu reprend la qualité réglée dans le projet")
                .clicked()
            {
                tune.report = None;
                tune.forget = true;
            }
        }
        Some(Err(e)) => {
            ui.label(muted(e.clone()));
        }
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toasts_are_short_and_name_the_file() {
        let path = std::env::temp_dir().join("scenes").join("niveau1.sescene");
        let text = format!("scène sauvegardée : {}", path.display());
        assert!(celebrated(&text));
        assert_eq!(toast_text(&text), "Scène sauvegardée : niveau1");
        assert_eq!(toast_text("rien à annuler\nsuite"), "Rien à annuler");
    }
}
