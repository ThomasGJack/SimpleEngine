//! Phase 220 : boutons et réglages des captures d'écran, et la carte montrée après chacune.

use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::{Id, Rect, RichText, Ui, pos2, vec2};

use super::EditorUi;
use crate::fx::{self, Toast, ToastKind};
use crate::icons::Icon;
use crate::prefs::Prefs;
use crate::shot::{Shortcut, ShotPrefs, ShotSize, Taken, Wanted};
use crate::state::{EditorState, Severity};
use crate::theme::{self, color};

/// Durée d'affichage de la carte, en secondes. Elle attend tant que la souris est dessus.
const LIFE: f64 = 8.0;

/// Largeur de l'image dans la carte, en points.
const WIDTH: f32 = 260.0;

/// Carte de la dernière capture.
struct Card {
    taken: Taken,
    texture: egui::TextureHandle,
    /// Fenêtre de la vue détachée : ses textures ne sont pas celles de la fenêtre principale.
    detached: bool,
    until: f64,
}

/// État des captures dans l'interface.
#[derive(Default)]
pub(super) struct ShotsUi {
    /// Captures déjà montrées.
    seen: u64,
    card: Option<Card>,
    /// La prochaine touche devient le raccourci.
    listening: bool,
    /// Pourquoi la touche essayée est refusée.
    refused: Option<String>,
    /// Ouvrir le menu des réglages à la prochaine image.
    pub want_menu: bool,
    /// Image relue pour le presse-papiers.
    copying: Option<Receiver<Result<egui::ColorImage, String>>>,
}

impl EditorUi {
    /// Prend une capture avec les réglages de la personne.
    pub fn take_shot(&mut self, state: &mut EditorState) {
        let ShotPrefs {
            size,
            with_editor,
            all_pixels,
            ..
        } = self.prefs.shot;
        state.take_shot(Wanted {
            size,
            with_editor,
            all_pixels,
        });
    }

    /// Raccourci choisi pour les captures.
    #[must_use]
    pub fn shot_shortcut(&self) -> Shortcut {
        self.prefs.shot.shortcut
    }

    /// Touche pressée : le raccourci des captures, ou celui en train d'être choisi. Vrai si les
    /// autres raccourcis doivent se taire à cette image.
    pub(super) fn shot_keys(&mut self, ui: &mut Ui, state: &mut EditorState) -> bool {
        let shortcut = self.prefs.shot.shortcut;
        if !self.shots.listening {
            let mut pressed = false;
            ui.input_mut(|i| {
                i.events.retain(|event| match event {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        repeat,
                        modifiers,
                        ..
                    } if shortcut.is(*modifiers, *key) => {
                        pressed |= !repeat;
                        false
                    }
                    _ => true,
                });
            });
            if pressed {
                self.take_shot(state);
            }
            return false;
        }
        let mut tried = None;
        ui.input_mut(|i| {
            i.events.retain(|event| match event {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    tried = Some((*modifiers, *key));
                    false
                }
                egui::Event::Text(_) => false,
                _ => true,
            });
        });
        match tried {
            None => {}
            Some((_, egui::Key::Escape)) => self.shots.listening = false,
            Some((modifiers, key)) => match Shortcut::new(modifiers, key) {
                Ok(shortcut) => {
                    self.shots.listening = false;
                    self.shots.refused = None;
                    let shot = ShotPrefs {
                        shortcut,
                        ..self.prefs.shot
                    };
                    self.change_shot_prefs(ui.ctx(), state, shot);
                }
                Err(e) => self.shots.refused = Some(e),
            },
        }
        true
    }

    fn change_shot_prefs(&mut self, ctx: &egui::Context, state: &mut EditorState, shot: ShotPrefs) {
        let new = Prefs {
            shot,
            ..self.prefs.clone()
        };
        self.change_prefs(ctx, state, new);
        // La palette montre le raccourci.
        self.palette_source = None;
    }

    /// Menu de la barre d'outils : prendre, régler, retrouver.
    pub(super) fn shots_menu(&mut self, ui: &mut Ui, state: &mut EditorState) {
        let button = fx::icon_button(ui, Icon::Photo, "Captures d'écran");
        let popup = egui::Popup::menu(&button)
            .id(Id::unique("captures"))
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let popup = if std::mem::take(&mut self.shots.want_menu) {
            popup.open_memory(egui::SetOpenCommand::Bool(true))
        } else {
            popup
        };
        let shown = popup.show(|ui| self.shots_menu_ui(ui, state));
        if shown.is_none() {
            self.shots.listening = false;
            self.shots.refused = None;
        }
    }

    fn shots_menu_ui(&mut self, ui: &mut Ui, state: &mut EditorState) {
        let mut shot = self.prefs.shot;
        let muted = |text: &str| RichText::new(text).color(color::muted()).small();
        if fx::primary_button(ui, Some(Icon::Photo), "Prendre la capture").clicked() {
            self.take_shot(state);
            ui.close();
        }
        ui.add_space(8.0);
        theme::section(ui, "Taille");
        let choices = ShotSize::ALL.map(|(size, _, label)| {
            let hint = match size {
                ShotSize::View => "L'image exacte de la vue, au pixel près",
                ShotSize::FullHd => "1920 × 1080",
                ShotSize::UltraHd => "3840 × 2160",
            };
            (size, None, label, hint)
        });
        ui.add_enabled_ui(!shot.with_editor, |ui| {
            if let Some(size) = fx::segments(ui, "taille_capture", shot.size, &choices) {
                shot.size = size;
            }
        });
        if shot.size != ShotSize::View && !shot.with_editor {
            ui.checkbox(&mut shot.all_pixels, "Toujours calculer tous les pixels");
            ui.label(muted(if shot.all_pixels {
                "Une partie très lourde peut se figer un court instant."
            } else {
                "Dans une partie très lourde, l'image est calculée plus petite puis agrandie, sans figer le jeu."
            }));
        }
        ui.checkbox(
            &mut shot.with_editor,
            "Garder la grille, les poignées et les panneaux",
        );
        if shot.with_editor {
            ui.label(muted("Toute la fenêtre de l'éditeur, à sa taille."));
        }
        ui.add_space(8.0);
        theme::section(ui, "Raccourci");
        ui.horizontal(|ui| {
            if self.shots.listening {
                ui.label("Appuie sur les touches voulues…");
                if ui.button("Garder l'ancien").clicked() {
                    self.shots.listening = false;
                }
            } else {
                let keys = shot.shortcut.to_string();
                ui.label(RichText::new(keys).monospace().color(color::accent()));
                if ui.button("Changer le raccourci").clicked() {
                    self.shots.listening = true;
                    self.shots.refused = None;
                }
            }
        });
        if let Some(why) = &self.shots.refused {
            ui.label(RichText::new(why).color(color::warn()).small());
        }
        ui.add_space(8.0);
        if ui.button("Ouvrir le dossier des captures").clicked() {
            open_shots(state, &state.shots_dir());
            ui.close();
        }
        if let Some(last) = state.shots.last.clone()
            && ui.button("Copier la dernière capture").clicked()
        {
            self.copy_shot(&last.path);
            ui.close();
        }
        if shot != self.prefs.shot {
            self.change_shot_prefs(ui.ctx(), state, shot);
        }
    }

    /// Met l'image dans le presse-papiers : un autre fil la relit, une image 4K figerait le jeu.
    fn copy_shot(&mut self, path: &Path) {
        let (sender, receiver) = channel();
        let path = path.to_owned();
        let job = move || {
            let image = image::open(&path)
                .map(|image| {
                    let image = image.into_rgba8();
                    let size = [image.width() as usize, image.height() as usize];
                    egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw())
                })
                .map_err(|e| format!("« {} » : {e}", path.display()));
            let _ = sender.send(image);
        };
        // Sans fil, l'expéditeur est perdu : `follow_copy` le dit.
        let _ = std::thread::Builder::new()
            .name("se-copie".to_owned())
            .spawn(job);
        self.shots.copying = Some(receiver);
    }

    fn follow_copy(&mut self, ctx: &egui::Context, state: &mut EditorState) {
        let Some(receiver) = &self.shots.copying else {
            return;
        };
        let result = match receiver.try_recv() {
            Err(TryRecvError::Empty) => {
                ctx.request_repaint();
                return;
            }
            Err(TryRecvError::Disconnected) => Err("lecture interrompue".to_owned()),
            Ok(result) => result,
        };
        self.shots.copying = None;
        match result {
            Ok(image) => {
                ctx.copy_image(image);
                self.toasts.push(Toast {
                    text: "Capture copiée".to_owned(),
                    icon: Icon::Check,
                    kind: ToastKind::Ok,
                    born: ctx.input(|i| i.time),
                });
            }
            Err(e) => state.say(Severity::Error, format!("copie impossible : {e}")),
        }
    }

    /// Carte de la dernière capture, en bas à droite de la fenêtre qui montre la vue.
    pub(super) fn shot_card(&mut self, ctx: &egui::Context, state: &mut EditorState) {
        let detached = self.current_window.is_some();
        self.follow_copy(ctx, state);
        let now = ctx.input(|i| i.time);
        let id = Id::unique("carte_capture");
        let other = self
            .shots
            .card
            .as_ref()
            .is_some_and(|c| c.detached != detached);
        if state.shots.count != self.shots.seen || other {
            self.shots.seen = state.shots.count;
            self.shots.card = state.shots.last.clone().map(|taken| Card {
                texture: ctx.load_texture(
                    "capture",
                    taken.thumb.clone(),
                    egui::TextureOptions::LINEAR,
                ),
                taken,
                detached,
                until: now + LIFE,
            });
            fx::forget(ctx, id);
        }
        // La carte de la capture d'avant n'entre pas dans une image de toute la fenêtre.
        if state.shots.wants_window() {
            return;
        }
        let Some(card) = &mut self.shots.card else {
            return;
        };
        if now >= card.until {
            self.shots.card = None;
            return;
        }
        let size = card.texture.resolution_vec2();
        let image = vec2(WIDTH, (WIDTH * size.y / size.x).min(WIDTH));
        let shown = fx::appear(ctx, id, 0.0, 0.2);
        let screen = ctx.content_rect();
        let corner = screen.right_bottom() - vec2(18.0, 42.0);
        let captured = self.game_mouse.captured();
        let (mut close, mut copy) = (false, false);
        let area = egui::Area::new(id)
            .order(egui::Order::Foreground)
            .interactable(!captured)
            .pivot(egui::Align2::RIGHT_BOTTOM)
            .fixed_pos(pos2(corner.x, corner.y + 12.0 * (1.0 - shown)))
            .show(ctx, |ui| {
                ui.multiply_opacity(shown);
                egui::Frame::new()
                    .fill(color::panel())
                    .stroke(egui::Stroke::new(1.0, color::border()))
                    .corner_radius(egui::CornerRadius::same(theme::PANEL_RADIUS))
                    .inner_margin(egui::Margin::same(10))
                    .shadow(theme::shadow(24, 120))
                    .show(ui, |ui| {
                        ui.set_width(WIDTH);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Capture enregistrée").strong());
                            let right = egui::Layout::right_to_left(egui::Align::Center);
                            ui.with_layout(right, |ui| {
                                close =
                                    fx::icon_button(ui, Icon::Close, "Fermer l'aperçu").clicked();
                            });
                        });
                        let (place, _) = ui.allocate_exact_size(image, egui::Sense::hover());
                        ui.painter().image(
                            card.texture.id(),
                            place,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            egui::Color32::WHITE,
                        );
                        let name = card.taken.path.file_name().unwrap_or_default();
                        let (width, height) = card.taken.size;
                        let text = format!("{} · {width} × {height}", name.to_string_lossy());
                        ui.label(RichText::new(text).color(color::muted()).small());
                        if card.taken.scale < 1.0 {
                            let drawn = (width as f32 * card.taken.scale).round();
                            let text = format!(
                                "Calculée sur {drawn} pixels de large puis agrandie, pour ne pas figer la partie. « Toujours calculer tous les pixels » est dans le menu des captures."
                            );
                            ui.label(RichText::new(text).color(color::muted()).small());
                        }
                        ui.horizontal(|ui| {
                            if ui.button("Ouvrir le dossier").clicked()
                                && let Some(folder) = card.taken.path.parent()
                            {
                                open_shots(state, folder);
                            }
                            copy = ui.button("Copier l'image").clicked();
                        });
                    });
            });
        if !captured && area.response.contains_pointer() {
            card.until = card.until.max(now + 2.0);
        }
        let path = copy.then(|| card.taken.path.clone());
        let left = card.until - now;
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(left.max(0.02)));
        if close {
            self.shots.card = None;
        }
        if let Some(path) = path {
            self.copy_shot(&path);
        }
    }
}

fn open_shots(state: &mut EditorState, folder: &Path) {
    let opened = std::fs::create_dir_all(folder).and_then(|()| se_starter::open_folder(folder));
    if let Err(e) = opened {
        state.say(Severity::Error, format!("{} : {e}", folder.display()));
    }
}
