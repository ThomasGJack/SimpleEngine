//! Écran d'accueil (phase 108) : nouveau projet à partir d'un modèle, projets récents,
//! exemples. Affiché au lancement sans projet, puis par Fichier > Nouveau projet ou ouvrir.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::{Align, CornerRadius, Layout, Margin, RichText, Sense, Stroke, Ui};
use se_starter::{Example, RecentProject, RecentProjects, TEMPLATES};

use super::{DiscardAction, EditorUi, ProjectAction};
use crate::state::{EditorState, Severity};
use crate::theme::{self, color};

/// Usage du dossier demandé à l'utilisateur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Browse {
    /// Dossier qui contiendra le nouveau projet.
    Parent,
    /// Projet à ouvrir.
    Project,
}

/// État de l'écran d'accueil.
pub struct WelcomePage {
    /// Affiché à la place de l'éditeur.
    pub open: bool,
    name: String,
    parent: String,
    template: usize,
    recent: Vec<RecentProject>,
    examples: Vec<Example>,
    previews: Vec<egui::TextureHandle>,
    browsing: Option<(Browse, Receiver<Option<PathBuf>>)>,
    error: Option<String>,
    loaded: bool,
    /// Un tutoriel commencé peut être repris.
    tutorial_started: bool,
}

impl Default for WelcomePage {
    fn default() -> Self {
        let parent = se_starter::default_projects_dir();
        Self {
            open: false,
            name: free_name(&parent),
            parent: parent.display().to_string(),
            template: 0,
            recent: Vec::new(),
            examples: Vec::new(),
            previews: Vec::new(),
            browsing: None,
            error: None,
            loaded: false,
            tutorial_started: false,
        }
    }
}

impl WelcomePage {
    /// Dossier proposé pour les nouveaux projets et les copies d'exemples.
    pub fn set_parent(&mut self, parent: &Path) {
        self.parent = parent.display().to_string();
        self.name = free_name(parent);
    }
}

/// Premier nom libre dans `parent` : « Mon jeu », « Mon jeu 2 »…
fn free_name(parent: &Path) -> String {
    (1..100)
        .map(|n| {
            if n == 1 {
                "Mon jeu".to_owned()
            } else {
                format!("Mon jeu {n}")
            }
        })
        .find(|name| se_starter::planned_dir(name, parent).is_ok())
        .unwrap_or_else(|| "Mon jeu".to_owned())
}

impl WelcomePage {
    /// Affiche l'écran d'accueil avec des listes à jour.
    pub fn show(&mut self) {
        self.open = true;
        self.loaded = false;
        self.error = None;
    }

    fn load(&mut self, ctx: &egui::Context, recent_file: &Path) {
        self.loaded = true;
        self.recent = RecentProjects::load(recent_file)
            .projects
            .into_iter()
            .filter(RecentProject::exists)
            .collect();
        self.examples = se_starter::engine_root()
            .map(|root| se_starter::examples(&root))
            .unwrap_or_default();
        self.name = free_name(Path::new(self.parent.trim()));
        if self.previews.is_empty() {
            self.previews = TEMPLATES
                .iter()
                .filter_map(|t| {
                    let image = image::load_from_memory(t.preview).ok()?.into_rgba8();
                    let size = [image.width() as usize, image.height() as usize];
                    Some(ctx.load_texture(
                        format!("modèle {}", t.id),
                        egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw()),
                        egui::TextureOptions::LINEAR,
                    ))
                })
                .collect();
        }
    }

    /// Ouvre le sélecteur de dossier du système sans bloquer l'interface.
    fn browse(&mut self, what: Browse) {
        if self.browsing.is_some() {
            return;
        }
        let start = PathBuf::from(self.parent.trim());
        let start = start
            .ancestors()
            .find(|p| p.is_dir())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        let title = match what {
            Browse::Parent => "Dossier du nouveau projet",
            Browse::Project => "Dossier du projet à ouvrir",
        };
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(se_starter::pick_folder(title, &start));
        });
        self.browsing = Some((what, rx));
    }

    /// Réponse du sélecteur : un projet à ouvrir, s'il en a choisi un.
    fn browsed(&mut self) -> Option<PathBuf> {
        let (what, rx) = self.browsing.as_ref()?;
        let answer = match rx.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => None,
        };
        let what = *what;
        self.browsing = None;
        let dir = answer?;
        if what == Browse::Project {
            return Some(dir);
        }
        self.parent = dir.display().to_string();
        None
    }

    /// Colonne de gauche. Rend le projet à créer quand l'utilisateur valide.
    fn new_project(&mut self, ui: &mut Ui) -> Option<ProjectAction> {
        ui.label(RichText::new("Nouveau projet").size(22.0).strong());
        ui.label(
            RichText::new("Chaque modèle est un petit jeu complet, à lancer puis à modifier.")
                .color(color::MUTED),
        );
        ui.add_space(8.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let count = TEMPLATES.len() as f32;
            let width = (ui.available_width() - 12.0 * (count - 1.0)) / count;
            for (index, template) in TEMPLATES.iter().enumerate() {
                let selected = self.template == index;
                let frame = egui::Frame::new()
                    .fill(if selected {
                        color::PANEL_HEADER
                    } else {
                        color::PANEL
                    })
                    .stroke(Stroke::new(
                        2.0,
                        if selected {
                            color::ACCENT
                        } else {
                            color::BORDER
                        },
                    ))
                    .corner_radius(CornerRadius::same(theme::PANEL_RADIUS))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.allocate_ui_with_layout(
                            egui::vec2(width - 24.0, CARD_HEIGHT),
                            Layout::top_down(Align::LEFT),
                            |ui| {
                                ui.set_width(width - 24.0);
                                ui.set_height(CARD_HEIGHT);
                                let size = egui::vec2(width - 24.0, (width - 24.0) * 9.0 / 16.0);
                                if let Some(preview) = self.previews.get(index) {
                                    ui.add(egui::Image::new((preview.id(), size)).corner_radius(6));
                                } else {
                                    ui.allocate_space(size);
                                }
                                ui.add_space(4.0);
                                ui.label(RichText::new(template.title).size(15.0).strong());
                                ui.label(RichText::new(template.summary).color(color::MUTED));
                            },
                        );
                    });
                let card = ui
                    .interact(
                        frame.response.rect,
                        egui::Id::unique(("modele", template.id)),
                        Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if card.clicked() {
                    self.template = index;
                }
            }
        });
        ui.add_space(14.0);
        egui::Grid::new("nouveau_projet")
            .num_columns(3)
            .spacing([10.0, 10.0])
            .show(ui, |ui| {
                ui.label("Nom");
                ui.add_sized([420.0, 26.0], egui::TextEdit::singleline(&mut self.name));
                ui.end_row();
                ui.label("Dossier");
                ui.add_sized([420.0, 26.0], egui::TextEdit::singleline(&mut self.parent));
                if ui
                    .add_enabled(self.browsing.is_none(), egui::Button::new("Parcourir…"))
                    .clicked()
                {
                    self.browse(Browse::Parent);
                }
                ui.end_row();
            });
        ui.add_space(6.0);
        let parent = PathBuf::from(self.parent.trim());
        let plan = if parent.is_absolute() {
            se_starter::planned_dir(&self.name, &parent).map_err(|e| e.to_string())
        } else {
            Err("indiquer un dossier complet, ou le choisir avec « Parcourir… »".to_owned())
        };
        match &plan {
            Ok(dir) => ui.label(
                RichText::new(format!("Le projet sera créé dans {}", dir.display()))
                    .color(color::MUTED),
            ),
            Err(e) => ui.label(RichText::new(e).color(color::WARN)),
        };
        ui.add_space(8.0);
        let mut create = false;
        ui.add_enabled_ui(plan.is_ok(), |ui| {
            create = theme::accent_button(ui, "Créer le projet").clicked();
        });
        create.then(|| ProjectAction::Create {
            name: self.name.clone(),
            parent,
            template: TEMPLATES[self.template.min(TEMPLATES.len() - 1)]
                .id
                .to_owned(),
        })
    }

    /// Colonne de droite : tutoriel, projets récents et exemples.
    fn lists(&mut self, ui: &mut Ui, resumable: bool) -> Option<ProjectAction> {
        let mut action = None;
        ui.label(RichText::new("Première fois ?").size(18.0).strong());
        ui.label(
            RichText::new(
                "Le tutoriel te guide dans l'éditeur, du premier objet au jeu compilé. \
                 Environ 15 minutes.",
            )
            .color(color::MUTED),
        );
        ui.horizontal(|ui| {
            let parent = PathBuf::from(self.parent.trim());
            if resumable && theme::accent_button(ui, "Reprendre le tutoriel").clicked() {
                action = Some(ProjectAction::Tutorial(parent.clone(), true));
            }
            if ui.button("Commencer le tutoriel").clicked() {
                action = Some(ProjectAction::Tutorial(parent, false));
            }
        });
        ui.add_space(8.0);
        ui.label(RichText::new("Ou un parcours court, selon ton envie :").color(color::MUTED));
        ui.horizontal_wrapped(|ui| {
            for guide in crate::guides::paths::GUIDES {
                if ui
                    .button(guide.title)
                    .on_hover_text(format!("{} {} min.", guide.summary, guide.minutes))
                    .clicked()
                {
                    let parent = PathBuf::from(self.parent.trim());
                    action = Some(ProjectAction::Guide(parent, guide.id.to_owned()));
                }
            }
        });
        ui.add_space(12.0);
        ui.label(RichText::new("Projets récents").size(18.0).strong());
        if self.recent.is_empty() {
            ui.label(RichText::new("Aucun projet pour l'instant.").color(color::MUTED));
        }
        egui::ScrollArea::vertical()
            .id_salt("recents")
            .max_height(170.0)
            .show(ui, |ui| {
                for project in &self.recent {
                    if row(ui, &project.name, &project.path.display().to_string()) {
                        action = Some(ProjectAction::Open(project.path.clone()));
                    }
                }
            });
        if ui
            .add_enabled(
                self.browsing.is_none(),
                egui::Button::new("Ouvrir un projet…"),
            )
            .on_hover_text("Choisir le dossier qui contient le fichier .seproj")
            .clicked()
        {
            self.browse(Browse::Project);
        }
        ui.add_space(16.0);
        ui.label(RichText::new("Ouvrir un exemple").size(18.0).strong());
        ui.label(
            RichText::new("L'exemple est copié dans le dossier choisi à gauche.")
                .color(color::MUTED),
        );
        if self.examples.is_empty() {
            ui.label(RichText::new("Exemples non installés.").color(color::MUTED));
        }
        egui::ScrollArea::vertical()
            .id_salt("exemples")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for example in &self.examples {
                    if row(ui, &example.name, &example.description) {
                        action = Some(ProjectAction::Example(
                            example.id.clone(),
                            PathBuf::from(self.parent.trim()),
                        ));
                    }
                }
            });
        action
    }
}

/// Hauteur du contenu d'une carte de modèle : aperçu, titre et trois lignes de texte.
const CARD_HEIGHT: f32 = 250.0;

/// Ligne cliquable : titre et détail.
fn row(ui: &mut Ui, title: &str, detail: &str) -> bool {
    let inner = egui::Frame::new()
        .fill(color::PANEL)
        .stroke(Stroke::new(1.0, color::BORDER))
        .corner_radius(CornerRadius::same(theme::CONTROL_RADIUS))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).strong());
            ui.add(egui::Label::new(RichText::new(detail).color(color::MUTED).small()).truncate());
        });
    let response = ui
        .interact(
            inner.response.rect,
            egui::Id::unique((title, detail)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.hovered() {
        ui.painter().rect_stroke(
            inner.response.rect,
            CornerRadius::same(theme::CONTROL_RADIUS),
            Stroke::new(1.0, color::ACCENT),
            egui::StrokeKind::Inside,
        );
    }
    response.clicked()
}

impl EditorUi {
    /// Dessine l'écran d'accueil sur toute la fenêtre.
    pub(super) fn welcome_ui(&mut self, ui: &mut Ui, state: &mut EditorState) {
        if !self.welcome.loaded {
            self.welcome.load(ui.ctx(), &state.recent_file);
            self.welcome.tutorial_started = state.tutorial_resumable();
        }
        let mut action = self.welcome.browsed().map(ProjectAction::Open);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(color::APP_BG)
                    .inner_margin(Margin::symmetric(32, 24)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("SimpleEngine")
                            .size(26.0)
                            .color(color::ACCENT)
                            .strong(),
                    );
                    ui.label(RichText::new(se_core::ENGINE_VERSION).color(color::MUTED));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if (state.project.is_some() || state.scene_path.is_some())
                            && ui.button("Revenir au projet").clicked()
                        {
                            self.welcome.open = false;
                        }
                        self.ai_pill(ui, state);
                    });
                });
                if let Some(e) = &self.welcome.error {
                    ui.label(RichText::new(e).color(color::ERROR));
                }
                ui.add_space(16.0);
                let resumable = self.welcome.tutorial_started;
                let side = (ui.available_width() * 0.32).clamp(280.0, 420.0);
                let height = ui.available_height();
                ui.horizontal_top(|ui| {
                    let left =
                        ui.available_width() - side - 24.0 - 2.0 * ui.spacing().item_spacing.x;
                    ui.allocate_ui_with_layout(
                        egui::vec2(left, height),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            ui.set_width(left);
                            if let Some(a) = self.welcome.new_project(ui) {
                                action = Some(a);
                            }
                        },
                    );
                    ui.add_space(24.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(side, height),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            ui.set_width(side);
                            if let Some(a) = self.welcome.lists(ui, resumable) {
                                action = Some(a);
                            }
                        },
                    );
                });
            });
        if let Some(action) = action {
            self.request_discard(DiscardAction::Project(action), state);
        }
    }

    /// Change de projet ; l'écran d'accueil reste ouvert avec l'erreur en cas d'échec.
    pub(super) fn change_project(&mut self, action: ProjectAction, state: &mut EditorState) {
        let result = match &action {
            ProjectAction::Open(path) => state.open_project(path),
            ProjectAction::Create {
                name,
                parent,
                template,
            } => state.create_project(name, parent, template).map(|_| ()),
            ProjectAction::Example(id, parent) => state.open_example(id, parent).map(|_| ()),
            ProjectAction::Tutorial(parent, resume) => state.start_tutorial(parent, *resume),
            ProjectAction::Guide(parent, id) => state.start_guide(id, parent),
        };
        match result {
            Ok(()) => self.project_changed(state),
            Err(e) => {
                state.say(Severity::Error, e.clone());
                self.welcome.error = Some(e);
            }
        }
    }

    /// Le projet a changé (écran d'accueil ou outil MCP) : les panneaux repartent de zéro, la
    /// disposition des fenêtres reste.
    pub(super) fn project_changed(&mut self, state: &EditorState) {
        let fresh = Self::default();
        let old = std::mem::replace(self, fresh);
        self.dock = old.dock;
        self.os_windows = old.os_windows;
        self.window_requests = old.window_requests;
        self.viewport_pixels = old.viewport_pixels;
        self.show_settings = old.show_settings;
        self.learn = old.learn;
        self.ai_link = old.ai_link;
        self.exit_requested = old.exit_requested;
        self.welcome.previews = old.welcome.previews;
        self.seen_project = state.project_generation;
    }
}
