//! Essai du jeu hors de la scène : où il se lance, son panneau ou sa fenêtre, et ce qu'on garde
//! des changements faits pendant qu'il tournait.

use egui::{Align2, Color32, Id, Rect, RichText, Sense, Ui};
use egui_dock::{Node, Split};

use super::{EditorUi, Tab, Viewer};
use crate::fx;
use crate::icons::Icon;
use crate::live_edits::PlayChange;
use crate::play_place::{GameWindow, PlayPlace};
use crate::prefs::Prefs;
use crate::state::{EditorState, PlayMode, Severity};
use crate::theme::{self, color};

/// Au-delà, la liste des changements défile.
const LIST_HEIGHT: f32 = 260.0;

/// Ce que la souris vise dans le jeu à cette image.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Aim {
    /// Le jeu tient la souris : il vise le centre.
    captured: bool,
    /// Ce clic ne fait que revenir au jeu.
    was_waiting: bool,
    pointer: Option<egui::Pos2>,
}

impl EditorUi {
    /// Choix de l'endroit où le jeu se lance, à côté de « Jouer ».
    pub(super) fn play_place_menu(&mut self, ui: &mut Ui, state: &mut EditorState) {
        let button = fx::icon_button(ui, Icon::Screens, "Où lancer le jeu");
        egui::Popup::menu(&button)
            .id(Id::unique("place_du_jeu"))
            .show(|ui| {
                ui.set_max_width(320.0);
                theme::section(ui, "Lancer le jeu");
                let now = state.play_place();
                for (place, _, label, hint) in PlayPlace::CHOICES {
                    if ui.radio(now == place, label).clicked() {
                        state.set_play_place(place);
                        ui.close();
                    }
                    ui.indent(label, |ui| {
                        ui.label(RichText::new(hint).color(color::muted()).small());
                    });
                }
            });
    }

    /// Ouvre, déplace ou ferme le panneau « Jeu » selon la partie en cours et la place choisie.
    pub(super) fn sync_game_tab(&mut self, state: &mut EditorState) {
        let place = state.game_apart();
        if place != Some(PlayPlace::Window) {
            self.os_windows.retain(|t| *t != Tab::Game);
        }
        if place != Some(PlayPlace::Beside)
            && let Some(path) = self.dock.find_tab(&Tab::Game)
        {
            let _ = self.dock.remove_tab(path);
        }
        match place {
            Some(PlayPlace::Window) if !self.os_windows.contains(&Tab::Game) => {
                self.os_windows.push(Tab::Game);
            }
            Some(PlayPlace::Beside) if self.dock.find_tab(&Tab::Game).is_none() => {
                match self.dock.find_tab(&Tab::Viewport) {
                    Some(path) => {
                        let _ = self.dock.set_active_tab(path);
                        let node = path.node_path();
                        self.dock
                            .split(node, Split::Right, 0.5, Node::leaf(Tab::Game));
                    }
                    // La scène a sa propre fenêtre : le jeu prend sa place.
                    None => self.focus_tab(Tab::Game),
                }
            }
            _ => {}
        }
    }

    /// Panneau détaché qui montre le jeu ; `None` : la fenêtre principale.
    #[must_use]
    pub fn game_window(&self, state: &mut EditorState) -> Option<Tab> {
        let tab = match state.game_apart() {
            Some(_) => Tab::Game,
            None => Tab::Viewport,
        };
        self.os_windows.contains(&tab).then_some(tab)
    }

    /// Retient la place de la fenêtre du jeu pour la prochaine partie.
    pub fn keep_game_window(&mut self, place: Option<GameWindow>, state: &mut EditorState) {
        if place.is_some() && place != self.prefs.game_window {
            self.prefs.game_window = place;
            if let Err(e) = self.prefs.save(&Prefs::file(&state.recent_file)) {
                state.say(Severity::Warn, e);
            }
        }
    }

    /// Partie arrêtée : ce qu'on garde des changements faits pendant qu'elle tournait.
    pub(super) fn play_changes_window(&mut self, ctx: &egui::Context, state: &mut EditorState) {
        // Ce que l'IA a changé seule ne demande rien à la personne.
        if state.mode() != PlayMode::Edit || state.pending_changes().iter().all(|c| c.by_ai) {
            return;
        }
        let lost = state.lost_changes();
        let (mut keep, mut drop) = (false, false);
        egui::Window::new("Garder tes changements ?")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_TOP, [0.0, 110.0])
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.label(
                    "La scène est revenue comme avant la partie. Coche ce que tu veux garder de \
                     ce que tu as changé pendant qu'elle tournait.",
                );
                ui.add_space(8.0);
                let changes = state.pending_changes();
                egui::ScrollArea::vertical()
                    .max_height(LIST_HEIGHT)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        for change in changes.iter_mut() {
                            change_row(ui, change);
                        }
                    });
                if lost > 0 {
                    let objects = se_command::count(lost, "objet");
                    let text = format!(
                        "{objects} en plus : créé par le jeu pendant la partie, impossible à garder"
                    );
                    ui.label(RichText::new(text).color(color::muted()).small());
                }
                ui.add_space(8.0);
                let chosen = changes.iter().filter(|c| c.keep).count();
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(chosen > 0, |ui| {
                        keep = fx::primary_button(ui, None, "Garder").clicked();
                    });
                    drop = ui.button("Tout abandonner").clicked();
                });
            });
        if keep {
            match state.keep_play_changes(|c| c.keep) {
                Ok(done) => {
                    state.discard_play_changes(|_| true);
                    state.say(
                        Severity::Info,
                        format!(
                            "{} de l'essai dans la scène (Ctrl+Z pour revenir)",
                            se_command::count(done.kept, "changement")
                        ),
                    );
                }
                Err(e) => state.say(Severity::Error, format!("changements de l'essai : {e}")),
            }
        } else if drop {
            state.discard_play_changes(|_| true);
        }
    }
}

fn change_row(ui: &mut Ui, change: &mut PlayChange) {
    ui.horizontal(|ui| {
        ui.checkbox(&mut change.keep, change.name.as_str());
        let by = if change.by_ai { " (par l'IA)" } else { "" };
        let text = format!("{}{by}", change.summary());
        ui.add(egui::Label::new(RichText::new(text).color(color::muted())).truncate());
    });
}

impl Viewer<'_> {
    /// Le jeu en cours, hors de la scène.
    pub(super) fn game_ui(&mut self, ui: &mut Ui) {
        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::BLACK);
        self.viewport.game_pixels = pixels(ui, rect);
        // Le temps de ce panneau, `self.viewport` est la vue du jeu.
        let Some(mut game) = self.viewport.game.take() else {
            return;
        };
        std::mem::swap(self.viewport, &mut *game);
        if let Some(id) = self.viewport.texture_id {
            egui::Image::new((id, rect.size())).paint_at(ui, rect);
        }
        let aim = self.game_input(ui, &response, rect);
        if !self.viewport.is_3d {
            self.game_clicks(&response, rect, aim);
        }
        if self.state.mode() == PlayMode::Playing {
            self.mouse_hint(&painter, rect);
        }
        std::mem::swap(self.viewport, &mut *game);
        self.viewport.game = Some(game);
    }

    /// Donne au jeu la souris, le clavier et la place du pointeur dans `rect`.
    pub(super) fn game_input(&mut self, ui: &Ui, response: &egui::Response, rect: Rect) -> Aim {
        let playing = self.state.mode() == PlayMode::Playing;
        // Le tri du moteur est montré dans la scène : la souris est à la vue, le clavier au jeu.
        let watching =
            self.viewport.is_3d && self.state.sort_view.is_some() && self.state.playing_in_scene();
        let travelling = watching && self.ui_state.travel.busy();
        // Dans sa propre fenêtre, le jeu a le clavier tant qu'elle est devant.
        let own = self.ui_state.current_window == Some(Tab::Game) && ui.input(|i| i.focused);
        let mouse = &mut self.ui_state.game_mouse;
        mouse.show();
        let captured = mouse.captured();
        // Un clic qui revient au jeu ne sert qu'à ça : il ne tire pas et n'appuie sur rien.
        let was_waiting = mouse.waiting();
        if playing && !watching && response.clicked() {
            mouse.click();
        }
        let hovered = response.hovered();
        self.ui_state.game_hovered = playing && (captured || hovered && !watching);
        self.ui_state.game_focus = playing && !travelling && mouse.game_has_input(hovered || own);
        self.ui_state.game_rect = rect;
        if captured {
            ui.ctx().set_cursor_icon(egui::CursorIcon::None);
            // Un champ de texte encore actif prendrait les touches du jeu.
            ui.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
        self.state.game.size = pixels(ui, rect);
        let pointer = if captured || was_waiting || watching {
            None
        } else {
            response.hover_pos()
        };
        if playing && let Some(pos) = pointer {
            let scale = ui.pixels_per_point();
            let clicked = response.clicked();
            let moved = ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
            self.state.game.click |= clicked;
            if clicked || moved {
                let p = (pos - rect.min) * scale;
                self.state.game.pointer = Some(glam::Vec2::new(p.x, p.y));
            }
        }
        Aim {
            captured,
            was_waiting,
            pointer,
        }
    }

    /// Le point visé et les clics d'un jeu en 2D.
    pub(super) fn game_clicks(&mut self, response: &egui::Response, rect: Rect, aim: Aim) {
        let playing = self.state.mode() == PlayMode::Playing;
        // Le point visé, pour les scripts (`input.mouse_position`).
        let aimed = if aim.captured {
            Some(rect.center())
        } else {
            aim.pointer
        };
        if playing && let Some(pos) = aimed {
            let point = self.viewport.screen_to_world(rect, pos).to_array();
            let world = &mut self.state.engine.world;
            world.insert_resource(se_core::MousePoint(Some(point)));
        }
        // Phase 135 : pendant le jeu, un clic va aux scripts (`on_click`).
        for button in self.ui_state.game_mouse.take_clicks() {
            let center = self.viewport.screen_to_world(rect, rect.center());
            if let Some(id) = self.viewport.pick(center) {
                client::pick::send_click(&mut self.state.engine.world, id, button);
            }
        }
        if playing
            && !aim.captured
            && !aim.was_waiting
            && let Some(pos) = response.interact_pointer_pos()
        {
            for (button, name) in [
                (egui::PointerButton::Primary, "left"),
                (egui::PointerButton::Secondary, "right"),
                (egui::PointerButton::Middle, "middle"),
            ] {
                if response.clicked_by(button)
                    && let Some(id) = self.viewport.pick(self.viewport.screen_to_world(rect, pos))
                {
                    client::pick::send_click(&mut self.state.engine.world, id, name);
                }
            }
        }
    }
}

/// Taille de `rect` en pixels.
fn pixels(ui: &Ui, rect: Rect) -> (u32, u32) {
    let scale = ui.ctx().pixels_per_point();
    (
        (rect.width() * scale).round().max(1.0) as u32,
        (rect.height() * scale).round().max(1.0) as u32,
    )
}
