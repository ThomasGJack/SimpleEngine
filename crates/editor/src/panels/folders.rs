//! Dossiers du panneau Fichiers : où l'on est, créer, renommer, déplacer à la souris ou au menu,
//! et le bouton « Ranger ».

use std::collections::BTreeSet;

use egui::{RichText, Ui};
use se_assetpipe::folders::{Folder, list_folders};

use super::assets::AssetDrag;
use super::{EditorUi, Viewer};
use crate::fx;
use crate::icons::{self, Icon};
use crate::state::{EditorState, PlayMode, Severity};
use crate::theme::{self, color};

/// Dossier des modèles intégrés : il n'existe pas sur le disque.
pub(super) const LIBRARY: &str = "@";
/// Nom de la racine des assets à l'écran.
const ROOT: &str = "Projet";

/// Où l'on est dans les fichiers, et ce qu'on y fait.
#[derive(Default)]
pub(super) struct Folders {
    /// Dossier montré : `""` pour la racine, [`LIBRARY`] pour les modèles intégrés.
    pub here: String,
    /// Dossiers du projet, racine comprise.
    pub known: Vec<Folder>,
    /// Fichiers et dossiers choisis (un dossier finit par « / »).
    pub picked: BTreeSet<String>,
    /// Modifications déjà prises en compte.
    pub seen: u64,
    ask: Option<Ask>,
}

/// Petite fenêtre ouverte.
enum Ask {
    New {
        name: String,
    },
    Rename {
        from: String,
        name: String,
        end: String,
    },
    Tidy {
        folder: String,
        count: usize,
        rows: Vec<(String, usize)>,
    },
}

/// Dossier qui contient `path`.
pub(super) fn parent(path: &str) -> &str {
    let path = path.trim_end_matches('/');
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// Dernier morceau d'un chemin.
pub(super) fn last(path: &str) -> &str {
    let path = path.trim_end_matches('/');
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// « 1 fichier », « 12 fichiers ».
pub(super) fn files(count: usize) -> String {
    format!("{count} fichier{}", if count > 1 { "s" } else { "" })
}

/// Un dossier comme il se lit : `images / joueur`.
pub(super) fn shown(dir: &str) -> String {
    if dir.is_empty() {
        ROOT.to_owned()
    } else {
        dir.replace('/', " / ")
    }
}

/// `item` peut aller dans `dir` : ni déjà dedans, ni dans lui-même.
fn can_go(item: &str, dir: &str) -> bool {
    let inside = item.ends_with('/') && format!("{dir}/").starts_with(item);
    !item.starts_with('@') && dir != LIBRARY && parent(item) != dir && !inside
}

impl Folders {
    /// Relit les dossiers ; celui qu'on regardait a pu disparaître.
    pub(super) fn refresh(&mut self, state: &EditorState) {
        self.known = list_folders(&state.assets_root).unwrap_or_default();
        self.seen = state.history.revision();
        while !self.here.is_empty()
            && self.here != LIBRARY
            && !self.known.iter().any(|f| f.path == self.here)
        {
            self.here = parent(&self.here).to_owned();
        }
        let root = &state.assets_root;
        self.picked.retain(|p| root.join(p).exists());
    }

    /// Montre `dir`.
    pub(super) fn open(&mut self, dir: &str) {
        self.here = dir.trim_end_matches('/').to_owned();
        self.picked.clear();
    }

    /// Ce qui bouge avec `item` : toute la sélection s'il en fait partie.
    pub(super) fn with(&self, item: &str) -> Vec<String> {
        if self.picked.contains(item) {
            self.picked.iter().cloned().collect()
        } else {
            vec![item.to_owned()]
        }
    }
}

impl Viewer<'_> {
    /// Chemin du dossier montré, « Nouveau dossier » et « Ranger ».
    pub(super) fn folder_bar(&mut self, ui: &mut Ui) {
        let here = self.ui_state.folders.here.clone();
        let edit = self.state.mode() == PlayMode::Edit && here != LIBRARY;
        let wide = ui.available_width() > 430.0;
        let mut go = None;
        ui.horizontal(|ui| {
            ui.add_enabled_ui(edit, |ui| {
                let new = if wide {
                    fx::icon_text_button(ui, Icon::Folder, "Nouveau dossier")
                } else {
                    fx::icon_button(ui, Icon::Folder, "Nouveau dossier")
                };
                if new.on_hover_text("Crée un dossier ici").clicked() {
                    self.ui_state.folders.ask = Some(Ask::New {
                        name: String::new(),
                    });
                }
                let tidy = if wide {
                    fx::icon_text_button(ui, Icon::Spark, "Ranger")
                } else {
                    fx::icon_button(ui, Icon::Spark, "Ranger")
                };
                let tidy = tidy.on_hover_text(
                    "Propose un dossier pour chaque fichier : images, sons, scripts, et les noms \
                     qui se ressemblent ensemble",
                );
                if tidy.clicked() {
                    self.ask_tidy(&here);
                }
            });
            ui.add_space(6.0);
            egui::ScrollArea::horizontal()
                .id_salt("chemin du dossier")
                .stick_to_right(true)
                .show(ui, |ui| {
                    let mut crumbs = vec![(String::new(), ROOT.to_owned())];
                    if here == LIBRARY {
                        crumbs.push((here.clone(), "Prêts à poser".to_owned()));
                    } else if !here.is_empty() {
                        for (at, _) in here.match_indices('/').chain([(here.len(), "")]) {
                            crumbs.push((here[..at].to_owned(), last(&here[..at]).to_owned()));
                        }
                    }
                    for (i, (dir, name)) in crumbs.iter().enumerate() {
                        if i > 0 {
                            let side = egui::vec2(12.0, ui.spacing().interact_size.y);
                            let (rect, _) = ui.allocate_exact_size(side, egui::Sense::hover());
                            let place =
                                egui::Rect::from_center_size(rect.center(), egui::vec2(12.0, 12.0));
                            icons::paint(ui.painter(), place, Icon::Chevron, color::muted());
                        }
                        let r = ui.selectable_label(*dir == here, name);
                        self.drop_in_folder(ui, &r, dir);
                        if r.clicked() {
                            go = Some(dir.clone());
                        }
                    }
                });
        });
        if let Some(dir) = go {
            self.ui_state.folders.open(&dir);
            // Cliquer le chemin montre le dossier, pas la recherche en cours.
            self.ui_state.assets_filter.clear();
            self.ui_state.assets_shown = super::assets::Shown::All;
        }
    }

    /// `r` reçoit les fichiers lâchés dessus et les range dans `dir`.
    pub(super) fn drop_in_folder(&mut self, ui: &Ui, r: &egui::Response, dir: &str) {
        let fits = |drag: &AssetDrag| drag.all().any(|item| can_go(item, dir));
        if r.dnd_hover_payload::<AssetDrag>().is_some_and(|d| fits(&d)) {
            ui.painter().rect_stroke(
                r.rect,
                theme::CONTROL_RADIUS,
                egui::Stroke::new(2.0, color::accent()),
                egui::StrokeKind::Inside,
            );
        }
        if let Some(drag) = r.dnd_release_payload::<AssetDrag>()
            && fits(&drag)
        {
            let items: Vec<String> = drag.all().map(str::to_owned).collect();
            self.move_into(&items, dir);
        }
    }

    /// Ce que tient la souris, écrit à côté d'elle.
    pub(super) fn drag_label(&self, ui: &Ui) {
        let Some(drag) = egui::DragAndDrop::payload::<AssetDrag>(ui.ctx()) else {
            return;
        };
        let Some(pos) = ui.input(|i| i.pointer.latest_pos()) else {
            return;
        };
        if !ui.clip_rect().contains(pos) {
            return;
        }
        let count = drag.all().count();
        let text = if count > 1 {
            format!("{count} éléments")
        } else {
            last(&drag.0).to_owned()
        };
        let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("fichiers tenus"));
        let painter = ui.ctx().layer_painter(layer);
        let galley = painter.layout_no_wrap(text, egui::FontId::proportional(13.0), color::text());
        let at = pos + egui::vec2(16.0, 12.0);
        let back = egui::Rect::from_min_size(at, galley.size()).expand2(egui::vec2(8.0, 4.0));
        painter.rect_filled(back, theme::CONTROL_RADIUS, color::panel_header());
        painter.galley(at, galley, color::text());
    }

    /// Range `items` dans `dir`. Ce qui s'y trouve déjà ne bouge pas.
    fn move_into(&mut self, items: &[String], dir: &str) {
        let pairs: Vec<(String, String)> = items
            .iter()
            .filter(|item| can_go(item, dir))
            // Un fichier choisi avec son dossier part avec lui.
            .filter(|item| {
                !items
                    .iter()
                    .any(|f| f.ends_with('/') && f != *item && item.starts_with(f.as_str()))
            })
            .map(|item| (item.trim_end_matches('/').to_owned(), format!("{dir}/")))
            .collect();
        let done = self.state.move_assets(&pairs);
        self.folder_changed();
        match done {
            Ok(count) => {
                self.ui_state.folders.picked.clear();
                self.state.say(
                    Severity::Info,
                    format!("{} dans « {} »", files(count), shown(dir)),
                );
            }
            Err(e) => self.state.say(Severity::Error, e),
        }
    }

    fn folder_changed(&mut self) {
        self.ui_state.assets_refreshed = None;
    }

    /// Menu du clic droit d'un fichier ou d'un dossier du projet.
    pub(super) fn folder_menu(&mut self, ui: &mut Ui, item: &str) {
        let is_folder = item.ends_with('/');
        if is_folder && ui.button("Ouvrir").clicked() {
            self.ui_state.folders.open(item);
            ui.close();
        }
        if self.state.mode() != PlayMode::Edit {
            return;
        }
        if ui.button("Renommer…").clicked() {
            let (name, end) = match last(item).rsplit_once('.') {
                Some((name, end)) if !is_folder => (name.to_owned(), format!(".{end}")),
                _ => (last(item).to_owned(), String::new()),
            };
            self.ui_state.folders.ask = Some(Ask::Rename {
                from: item.trim_end_matches('/').to_owned(),
                name,
                end,
            });
            ui.close();
        }
        let items = self.ui_state.folders.with(item);
        let mut target = None;
        ui.menu_button("Déplacer vers", |ui| {
            egui::ScrollArea::vertical()
                .max_height(280.0)
                .show(ui, |ui| {
                    for folder in &self.ui_state.folders.known {
                        if items.iter().any(|i| can_go(i, &folder.path))
                            && ui.button(shown(&folder.path)).clicked()
                        {
                            target = Some(folder.path.clone());
                            ui.close();
                        }
                    }
                });
        });
        if let Some(dir) = target {
            self.move_into(&items, &dir);
        }
        if is_folder {
            let dir = item.trim_end_matches('/');
            let full = self
                .ui_state
                .folders
                .known
                .iter()
                .any(|f| f.path == dir && f.total > 0);
            let remove = ui
                .add_enabled(!full, egui::Button::new("Supprimer le dossier"))
                .on_disabled_hover_text("Il contient encore des fichiers : déplace-les d'abord");
            if remove.clicked() {
                if let Err(e) = self.state.remove_folder(dir) {
                    self.state.say(Severity::Error, e);
                }
                self.folder_changed();
                ui.close();
            }
        }
    }

    fn ask_tidy(&mut self, folder: &str) {
        match self.state.planned_tidy(folder) {
            Ok(tidy) if tidy.plan.moves.is_empty() => {
                self.state.say(Severity::Info, "tout est déjà rangé ici");
            }
            Ok(tidy) => {
                self.ui_state.folders.ask = Some(Ask::Tidy {
                    folder: folder.to_owned(),
                    count: tidy.plan.moves.len(),
                    rows: tidy.folders.into_iter().collect(),
                });
            }
            Err(e) => self.state.say(Severity::Error, e),
        }
    }
}

/// Champ de nom, pris par le clavier à l'ouverture ; vrai si Entrée vient d'être tapée.
fn name_field(ui: &mut Ui, name: &mut String, hint: &str) -> bool {
    let field = ui.add(
        egui::TextEdit::singleline(name)
            .hint_text(hint)
            .desired_width(f32::INFINITY),
    );
    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if !enter && !field.has_focus() && ui.memory(|m| m.focused().is_none()) {
        field.request_focus();
    }
    enter
}

impl EditorUi {
    /// Fenêtres « Créer un dossier », « Changer le nom » et « Ranger les fichiers ».
    pub(super) fn folder_windows(&mut self, ctx: &egui::Context, state: &mut EditorState) {
        let Some(mut ask) = self.folders.ask.take() else {
            return;
        };
        let here = match self.folders.here.as_str() {
            LIBRARY => "",
            here => here,
        };
        let title = match &ask {
            Ask::New { .. } => "Créer un dossier",
            Ask::Rename { .. } => "Changer le nom",
            Ask::Tidy { .. } => "Ranger les fichiers",
        };
        let (mut open, mut go) = (true, false);
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(360.0)
            .show(ctx, |ui| match &mut ask {
                Ask::New { name } => {
                    ui.label(
                        RichText::new(format!("Dans « {} »", shown(here))).color(color::muted()),
                    );
                    go = name_field(ui, name, "ennemis");
                    ui.add_space(8.0);
                    ui.add_enabled_ui(!name.trim().is_empty(), |ui| {
                        go |= theme::accent_button(ui, "Créer le dossier").clicked();
                    });
                }
                Ask::Rename { from, name, end } => {
                    ui.label(RichText::new(format!("« {} »", last(from))).color(color::muted()));
                    go = name_field(ui, name, "nouveau nom");
                    if !end.is_empty() {
                        ui.label(
                            RichText::new(format!("La fin « {end} » est gardée"))
                                .color(color::muted())
                                .small(),
                        );
                    }
                    ui.add_space(8.0);
                    ui.add_enabled_ui(!name.trim().is_empty(), |ui| {
                        go |= theme::accent_button(ui, "Renommer").clicked();
                    });
                }
                Ask::Tidy { count, rows, .. } => {
                    ui.label(format!("{} à ranger :", files(*count)));
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .max_height(260.0)
                        .show(ui, |ui| {
                            egui::Grid::new("rangement")
                                .num_columns(2)
                                .spacing([24.0, 4.0])
                                .show(ui, |ui| {
                                    for (dir, count) in rows.iter() {
                                        ui.label(shown(dir));
                                        ui.label(
                                            RichText::new(files(*count)).color(color::muted()),
                                        );
                                        ui.end_row();
                                    }
                                });
                        });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(
                            "Les scènes et les scripts suivent. Ctrl+Z remet tout en place.",
                        )
                        .color(color::muted())
                        .small(),
                    );
                    ui.add_space(8.0);
                    go = theme::accent_button(ui, "Tout ranger").clicked();
                }
            });
        if !go {
            if open && !ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.folders.ask = Some(ask);
            }
            return;
        }
        let under = |dir: &str, name: &str| {
            let name = name.trim();
            if dir.is_empty() {
                name.to_owned()
            } else {
                format!("{dir}/{name}")
            }
        };
        let done = match &ask {
            Ask::New { name } if name.trim().is_empty() => return,
            Ask::Rename { name, .. } if name.trim().is_empty() => return,
            Ask::New { name } => state.create_folder(&under(here, name)),
            Ask::Rename { from, name, end } => {
                let to = under(parent(from), &format!("{}{end}", name.trim()));
                state.move_assets(&[(from.clone(), to)]).map(|_| ())
            }
            Ask::Tidy { folder, .. } => state.tidy_assets(folder).map(|count| {
                let text = format!("rangement terminé, {} (Ctrl+Z pour revenir)", files(count));
                state.say(Severity::Info, text);
            }),
        };
        self.assets_refreshed = None;
        if let Err(e) = done {
            state.say(Severity::Error, e);
            // Le nom tapé reste, à corriger.
            if !matches!(ask, Ask::Tidy { .. }) {
                self.folders.ask = Some(ask);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_never_goes_into_itself() {
        assert!(can_go("images/a.png", "") && can_go("images/a.png", "images/b"));
        assert!(!can_go("images/a.png", "images") && !can_go("a.png", ""));
        assert!(!can_go("images/", "images/b") && !can_go("images/", "images"));
        assert!(can_go("images/", "images2") && !can_go("@chaise", "images"));
        assert!(!can_go("a.png", LIBRARY));
        assert_eq!((parent("a/b/"), last("a/b/")), ("a", "b"));
    }
}
