//! Écran d'accueil (phase 108) : nouveau projet à partir d'un modèle, projets récents,
//! exemples. Affiché au lancement sans projet, puis par Fichier > Nouveau projet ou ouvrir.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::{
    Align, CornerRadius, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, Vec2, pos2, vec2,
};
use se_starter::{Example, RecentProject, RecentProjects, TEMPLATES};

use super::{DiscardAction, EditorUi, ProjectAction};
use crate::fx;
use crate::icons::{self, Icon};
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
    page: Page,
    name: String,
    parent: String,
    template: usize,
    recent: Vec<RecentProject>,
    examples: Vec<Example>,
    previews: Vec<egui::TextureHandle>,
    /// Icône du moteur, sur fond sombre puis sur fond clair.
    logo: [Option<egui::TextureHandle>; 2],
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
            page: Page::Home,
            name: free_name(&parent),
            parent: parent.display().to_string(),
            template: 0,
            recent: Vec::new(),
            examples: Vec::new(),
            previews: Vec::new(),
            logo: [None, None],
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
        self.page = Page::Home;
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
            self.logo = [
                picture(ctx, "logo", LOGO),
                picture(ctx, "logo clair", LOGO_LIGHT),
            ];
            self.previews = TEMPLATES
                .iter()
                .filter_map(|t| picture(ctx, t.id, t.preview))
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
}

/// Icône du moteur.
const LOGO: &[u8] = include_bytes!("../../../../assets/branding/png/icone/icone_128.png");
const LOGO_LIGHT: &[u8] =
    include_bytes!("../../../../assets/branding/png/icone/icone_fond_clair_1024.png");

fn picture(ctx: &egui::Context, name: &str, png: &[u8]) -> Option<egui::TextureHandle> {
    let mut image = image::load_from_memory(png).ok()?;
    if image.width() > 640 {
        // Une grande image réduite d'un coup par le GPU a des bords crénelés.
        image = image.thumbnail(128, 128);
    }
    let image = image.into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let pixels = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
    Some(ctx.load_texture(
        format!("accueil {name}"),
        pixels,
        egui::TextureOptions::LINEAR,
    ))
}

/// Page de l'écran d'accueil.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Page {
    #[default]
    Home,
    New,
    Examples,
}

/// Largeur de la colonne de navigation.
const NAV: f32 = 208.0;
/// Largeur maximale du contenu : au-delà, les lignes deviennent trop longues à lire.
const CONTENT: f32 = 1180.0;

/// Carte cliquable qui se soulève sous la souris et arrive en glissant à la première image.
/// `paint` reçoit la place de la carte et l'avancement du survol.
fn card(
    ui: &mut Ui,
    label: &str,
    size: Vec2,
    order: usize,
    look: Card,
    paint: impl FnOnce(&Ui, Rect),
) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let id = egui::Id::unique(("carte", label));
    let r = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if r.gained_focus() {
        r.scroll_to_me(None);
    }
    let hover = ui
        .ctx()
        .animate_bool_responsive(id.with("survol"), r.hovered() || r.has_focus());
    let t = fx::appear(ui.ctx(), id, order as f32 * 0.045, 0.32);
    let lift = 14.0 * (1.0 - t) - 3.0 * hover;
    let body = rect.translate(vec2(0.0, lift));
    // Hors du flux : la carte bouge sans pousser ses voisines.
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(body));
    {
        let ui = &mut inner;
        ui.multiply_opacity(t);
        let painter = ui.painter();
        let (fill, line) = match look {
            Card::Main => {
                fx::glow(
                    painter,
                    body,
                    theme::PANEL_RADIUS,
                    color::accent(),
                    0.35 + 0.65 * hover,
                );
                (color::accent(), egui::Color32::TRANSPARENT)
            }
            Card::Plain | Card::Chosen => {
                painter.add(
                    theme::shadow(14, (70.0 * hover) as u8)
                        .as_shape(body, CornerRadius::same(theme::PANEL_RADIUS)),
                );
                let fill = color::panel().lerp_to_gamma(color::panel_header(), hover);
                let rest = if matches!(look, Card::Chosen) {
                    color::accent()
                } else {
                    color::border()
                };
                (fill, rest.lerp_to_gamma(color::accent(), hover))
            }
        };
        let width = if matches!(look, Card::Chosen) {
            2.0
        } else {
            1.0
        };
        painter.rect(
            body,
            theme::PANEL_RADIUS,
            fill,
            Stroke::new(width, line),
            egui::StrokeKind::Inside,
        );
        paint(ui, body);
    }
    r
}

/// Aspect d'une carte.
#[derive(Clone, Copy)]
enum Card {
    /// L'action principale, pleine couleur.
    Main,
    Plain,
    /// Choix en cours.
    Chosen,
}

/// Texte sur plusieurs lignes dans `rect`, coupé proprement s'il déborde.
fn text(ui: &Ui, rect: Rect, text: &str, font: egui::FontId, ink: egui::Color32) -> f32 {
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), font.clone(), ink, rect.width());
    let line = ui.ctx().fonts_mut(|f| f.row_height(&font));
    job.wrap.max_rows = ((rect.height() / line).floor() as usize).max(1);
    let galley = ui.painter().layout_job(job);
    let height = galley.size().y;
    ui.painter().galley(rect.min, galley, ink);
    height
}

/// Grande carte d'action : icône, titre, une phrase.
fn action_card(
    ui: &mut Ui,
    size: Vec2,
    order: usize,
    main: bool,
    icon: Icon,
    title: &str,
    detail: &str,
) -> egui::Response {
    let look = if main { Card::Main } else { Card::Plain };
    card(ui, title, size, order, look, |ui, rect| {
        let (ink, soft, badge) = if main {
            (
                color::on_accent(),
                color::on_accent().gamma_multiply(0.85),
                egui::Color32::from_white_alpha(56),
            )
        } else {
            (color::text(), color::muted(), color::selection())
        };
        if main {
            sparks(ui, rect);
        }
        let mark = Rect::from_min_size(rect.min + vec2(18.0, 18.0), Vec2::splat(42.0));
        ui.painter().rect_filled(mark, 11.0, badge);
        let icon_ink = if main { ink } else { color::accent() };
        icons::paint(ui.painter(), mark.shrink(10.0), icon, icon_ink);
        let inside = Rect::from_min_max(rect.min + vec2(18.0, 74.0), rect.max - vec2(18.0, 12.0));
        let used = text(ui, inside, title, theme::bold(17.0), ink);
        let rest = inside.with_min_y(inside.top() + used + 4.0);
        text(ui, rest, detail, egui::FontId::proportional(13.0), soft);
    })
}

/// Étincelles claires sur la carte principale.
fn sparks(ui: &Ui, rect: Rect) {
    let time = if fx::motion(ui.ctx()) {
        ui.input(|i| i.time) as f32
    } else {
        0.0
    };
    let painter = ui.painter().with_clip_rect(rect.shrink(2.0));
    for i in 0..9 {
        let i = i as f32;
        let life = (time * (0.10 + 0.012 * i) + i * 0.377).fract();
        let x = rect.right() - rect.width() * (0.05 + 0.5 * (i * 0.618).fract());
        let y = rect.bottom() - rect.height() * life;
        let fade = (life * std::f32::consts::PI).sin();
        painter.circle_filled(
            pos2(x + (time + i).sin() * 5.0, y),
            1.2 + (i * 0.71).fract() * 1.8,
            egui::Color32::WHITE.gamma_multiply(0.45 * fade),
        );
    }
}

/// Titre d'une partie de la page.
fn heading(ui: &mut Ui, title: &str) {
    ui.add_space(18.0);
    ui.label(RichText::new(title).font(theme::bold(16.0)));
    ui.add_space(4.0);
}

/// Colonnes et largeur des cartes d'au moins `least` points.
fn columns(ui: &Ui, least: f32, most: usize) -> (usize, f32) {
    let width = ui.available_width();
    let count = (((width + GAP) / (least + GAP)).floor() as usize).clamp(1, most);
    (count, (width - GAP * (count as f32 - 1.0)) / count as f32)
}

const GAP: f32 = 12.0;

/// Petites cartes « titre et détail » en grille. Rend le rang de celle cliquée.
fn small_cards<'a>(
    ui: &mut Ui,
    icon: Icon,
    first: usize,
    list: impl ExactSizeIterator<Item = (&'a str, &'a str)>,
) -> Option<usize> {
    let mut clicked = None;
    let (count, width) = columns(ui, 270.0, 3);
    let mut list = list.enumerate().peekable();
    ui.spacing_mut().item_spacing = vec2(GAP, GAP);
    while list.peek().is_some() {
        ui.horizontal(|ui| {
            for (index, (title, detail)) in list.by_ref().take(count) {
                let size = vec2(width, 66.0);
                let r = card(
                    ui,
                    title,
                    size,
                    (first + index).min(16),
                    Card::Plain,
                    |ui, rect| {
                        let mark =
                            Rect::from_min_size(rect.min + vec2(14.0, 17.0), Vec2::splat(32.0));
                        ui.painter().rect_filled(mark, 9.0, color::selection());
                        icons::paint(ui.painter(), mark.shrink(8.0), icon, color::accent());
                        let inside = Rect::from_min_max(
                            rect.min + vec2(58.0, 12.0),
                            rect.max - vec2(12.0, 6.0),
                        );
                        let top = inside.with_max_y(inside.top() + 20.0);
                        text(ui, top, title, theme::bold(14.0), color::text());
                        let bottom = inside
                            .with_min_y(inside.top() + 22.0)
                            .with_max_y(inside.top() + 40.0);
                        text(
                            ui,
                            bottom,
                            detail,
                            egui::FontId::proportional(12.0),
                            color::muted(),
                        );
                    },
                );
                if r.on_hover_text(detail).clicked() {
                    clicked = Some(index);
                }
            }
        });
    }
    clicked
}

/// Élément de la colonne de navigation.
fn nav(ui: &mut Ui, icon: Icon, label: &str, on: bool) -> bool {
    let size = vec2(ui.available_width(), 38.0);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, label));
    let hover = ui
        .ctx()
        .animate_bool_responsive(r.id.with("survol"), r.hovered() || r.has_focus());
    let lit = ui.ctx().animate_bool_responsive(r.id.with("allumé"), on);
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        theme::CONTROL_RADIUS,
        color::hover().gamma_multiply(hover * 0.7),
    );
    painter.rect_filled(
        rect,
        theme::CONTROL_RADIUS,
        color::selection().gamma_multiply(lit),
    );
    let ink = color::text().lerp_to_gamma(color::accent(), lit);
    let mark = Rect::from_center_size(rect.left_center() + vec2(20.0, 0.0), Vec2::splat(18.0));
    icons::paint(painter, mark, icon, ink);
    painter.text(
        rect.left_center() + vec2(40.0 + 2.0 * hover, 0.0),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(14.5),
        ink,
    );
    r.clicked()
}

impl WelcomePage {
    fn go(&mut self, page: Page) {
        self.page = page;
        self.error = None;
    }

    /// Page « Nouveau jeu ». Rend le projet à créer quand la personne valide.
    fn new_project(&mut self, ui: &mut Ui) -> Option<ProjectAction> {
        ui.label(RichText::new("Nouveau jeu").font(theme::bold(26.0)));
        ui.label(
            RichText::new("Un petit jeu complet à lancer puis à modifier, ou un projet vide.")
                .color(color::muted()),
        );
        ui.add_space(12.0);
        let (count, width) = columns(ui, 200.0, TEMPLATES.len());
        let picture = (width - 20.0) * 9.0 / 16.0;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(GAP, GAP);
            for (row, templates) in TEMPLATES.chunks(count).enumerate() {
                ui.horizontal(|ui| {
                    for (column, template) in templates.iter().enumerate() {
                        let index = row * count + column;
                        let look = if self.template == index {
                            Card::Chosen
                        } else {
                            Card::Plain
                        };
                        let preview = self.previews.get(index).map(egui::TextureHandle::id);
                        let size = vec2(width, picture + 116.0);
                        let r = card(ui, template.title, size, index, look, |ui, rect| {
                            let place = Rect::from_min_size(
                                rect.min + vec2(10.0, 10.0),
                                vec2(width - 20.0, picture),
                            );
                            if let Some(id) = preview {
                                egui::Image::new((id, place.size()))
                                    .corner_radius(8)
                                    .paint_at(ui, place);
                            }
                            let inside = Rect::from_min_max(
                                pos2(place.left() + 2.0, place.bottom() + 10.0),
                                rect.max - vec2(12.0, 8.0),
                            );
                            let used =
                                text(ui, inside, template.title, theme::bold(15.0), color::text());
                            let rest = inside.with_min_y(inside.top() + used + 3.0);
                            let small = egui::FontId::proportional(13.0);
                            text(ui, rest, template.summary, small, color::muted());
                        });
                        if r.clicked() {
                            self.template = index;
                        }
                    }
                });
            }
        });
        ui.add_space(16.0);
        let field = (ui.available_width() - 240.0).clamp(160.0, 460.0);
        egui::Grid::new("nouveau_projet")
            .num_columns(3)
            .spacing([10.0, 10.0])
            .show(ui, |ui| {
                ui.label("Nom");
                ui.add_sized([field, 30.0], egui::TextEdit::singleline(&mut self.name));
                ui.end_row();
                ui.label("Dossier");
                ui.add_sized([field, 30.0], egui::TextEdit::singleline(&mut self.parent));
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
                    .color(color::muted()),
            ),
            Err(e) => ui.label(RichText::new(e).color(color::warn())),
        };
        ui.add_space(8.0);
        let mut create = false;
        ui.add_enabled_ui(plan.is_ok(), |ui| {
            create = fx::primary_button(ui, Some(Icon::Spark), "Créer le projet").clicked();
        });
        create.then(|| ProjectAction::Create {
            name: self.name.clone(),
            parent,
            template: TEMPLATES[self.template.min(TEMPLATES.len() - 1)]
                .id
                .to_owned(),
        })
    }

    /// Page d'accueil : les trois débuts possibles, puis les projets récents et des exemples.
    fn home(&mut self, ui: &mut Ui, ai: &mut bool) -> Option<ProjectAction> {
        let mut action = None;
        ui.label(RichText::new("Que veux-tu créer ?").font(theme::bold(28.0)));
        ui.label(
            RichText::new(
                "Un jeu 2D, un monde en 3D, une course, une partie en ligne : tout part d'ici.",
            )
            .color(color::muted()),
        );
        ui.add_space(14.0);
        let (count, width) = columns(ui, 230.0, 3);
        let size = vec2(width, 168.0);
        let parent = PathBuf::from(self.parent.trim());
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(GAP, GAP);
            let mut cards = 0..3;
            while !cards.is_empty() {
                ui.horizontal(|ui| {
                    for index in cards.by_ref().take(count) {
                        match index {
                            0 => {
                                let r = action_card(
                                    ui,
                                    size,
                                    0,
                                    true,
                                    Icon::Plus,
                                    "Nouveau jeu",
                                    "Choisis un modèle : il se joue tout de suite, puis tu changes ce que tu veux.",
                                );
                                if r.clicked() {
                                    self.go(Page::New);
                                }
                            }
                            1 => {
                                let title = "Faire mon premier jeu";
                                let detail = "Le tutoriel te guide pas à pas, du premier objet au jeu terminé. Environ 15 minutes.";
                                let r = action_card(ui, size, 1, false, Icon::Book, title, detail);
                                if r.clicked() {
                                    action = Some(ProjectAction::Tutorial(
                                        parent.clone(),
                                        self.tutorial_started,
                                    ));
                                }
                            }
                            _ => {
                                let title = "Brancher une IA";
                                let detail = "Claude, Codex ou LM Studio construisent le jeu avec toi : tu décris, l'IA pose, règle et essaie.";
                                let r = action_card(ui, size, 2, false, Icon::Plug, title, detail);
                                *ai |= r.clicked();
                            }
                        }
                    }
                });
            }
        });
        if self.tutorial_started {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Un tutoriel est commencé.").color(color::muted()));
                if ui.button("Reprendre le tutoriel").clicked() {
                    action = Some(ProjectAction::Tutorial(parent.clone(), true));
                }
                if ui.button("Commencer le tutoriel").clicked() {
                    action = Some(ProjectAction::Tutorial(parent.clone(), false));
                }
            });
        }
        heading(ui, "Apprendre en jouant");
        let guides = crate::guides::paths::GUIDES;
        let details: Vec<String> = guides
            .iter()
            .map(|g| format!("{} min. {}", g.minutes, g.summary))
            .collect();
        let list = guides.iter().map(|g| g.title);
        let list = list.zip(details.iter().map(String::as_str));
        if let Some(guide) = small_cards(ui, Icon::Book, 3, list).and_then(|i| guides.get(i)) {
            action = Some(ProjectAction::Guide(parent.clone(), guide.id.to_owned()));
        }
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Projets récents").font(theme::bold(16.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(self.browsing.is_none(), |ui| {
                    if fx::icon_text_button(ui, Icon::Folder, "Ouvrir un projet…")
                        .on_hover_text("Choisir le dossier qui contient le fichier .seproj")
                        .clicked()
                    {
                        self.browse(Browse::Project);
                    }
                });
            });
        });
        ui.add_space(4.0);
        if self.recent.is_empty() {
            ui.label(
                RichText::new("Tes projets apparaîtront ici, prêts à être repris.")
                    .color(color::muted()),
            );
        }
        let recent: Vec<(String, String)> = self
            .recent
            .iter()
            .take(9)
            .map(|p| (p.name.clone(), p.path.display().to_string()))
            .collect();
        let list = recent.iter().map(|(n, p)| (n.as_str(), p.as_str()));
        if let Some(project) =
            small_cards(ui, Icon::Gamepad, 3, list).and_then(|i| self.recent.get(i))
        {
            action = Some(ProjectAction::Open(project.path.clone()));
        }
        action.or(self.examples_ui(ui, 3))
    }

    /// Exemples du moteur, à copier puis à ouvrir.
    fn examples_ui(&mut self, ui: &mut Ui, most: usize) -> Option<ProjectAction> {
        heading(ui, "Ouvrir un exemple");
        if self.examples.is_empty() {
            ui.label(RichText::new("Exemples non installés.").color(color::muted()));
            return None;
        }
        let list = self
            .examples
            .iter()
            .take(most)
            .map(|e| (e.name.as_str(), e.description.as_str()))
            .collect::<Vec<_>>();
        let clicked = small_cards(ui, Icon::Play, 6, list.into_iter());
        ui.label(
            RichText::new(format!("L'exemple est copié dans {}", self.parent.trim()))
                .color(color::muted())
                .small(),
        );
        if self.examples.len() > most
            && fx::icon_text_button(ui, Icon::More, "Tous les exemples").clicked()
        {
            self.go(Page::Examples);
        }
        let example = self.examples.get(clicked?)?;
        Some(ProjectAction::Example(
            example.id.clone(),
            PathBuf::from(self.parent.trim()),
        ))
    }
}

impl EditorUi {
    /// Dessine l'écran d'accueil sur toute la fenêtre.
    pub(super) fn welcome_ui(&mut self, ui: &mut Ui, state: &mut EditorState) {
        if !self.welcome.loaded {
            self.welcome.load(ui.ctx(), &state.recent_file);
            self.welcome.tutorial_started = state.tutorial_resumable();
        }
        let mut action = self.welcome.browsed().map(ProjectAction::Open);
        egui::Panel::left("accueil_navigation")
            .resizable(false)
            .exact_size(NAV)
            .frame(
                egui::Frame::new()
                    .fill(color::panel())
                    .inner_margin(Margin::symmetric(14, 18)),
            )
            .show(ui, |ui| self.welcome_nav(ui, state));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(color::app_bg()))
            .show(ui, |ui| {
                fx::embers(ui.painter(), ui.max_rect(), 34);
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        let width = ui.available_width();
                        let inside = (width - 64.0).min(CONTENT);
                        ui.horizontal_top(|ui| {
                            ui.add_space((width - inside) / 2.0);
                            ui.vertical(|ui| {
                                ui.set_width(inside - 16.0);
                                ui.add_space(30.0);
                                if let Some(e) = &self.welcome.error {
                                    ui.label(RichText::new(e).color(color::error()));
                                    ui.add_space(8.0);
                                }
                                if self.welcome.page == Page::Home {
                                    self.reports_question(ui, state);
                                }
                                let mut ai = false;
                                let done = match self.welcome.page {
                                    Page::Home => self.welcome.home(ui, &mut ai),
                                    Page::New => self.welcome.new_project(ui),
                                    Page::Examples => self.welcome.examples_ui(ui, usize::MAX),
                                };
                                if ai {
                                    self.open_ai_assistant();
                                }
                                if done.is_some() {
                                    action = done;
                                }
                                ui.add_space(30.0);
                            });
                        });
                    });
            });
        if let Some(action) = action {
            self.request_discard(DiscardAction::Project(action), state);
        }
    }

    fn welcome_nav(&mut self, ui: &mut Ui, state: &mut EditorState) {
        let light = usize::from(self.prefs.light(ui.ctx()));
        if let Some(logo) = &self.welcome.logo[light] {
            ui.add(egui::Image::new((logo.id(), Vec2::splat(56.0))).alt_text("Logo SimpleEngine"));
        }
        ui.label(
            RichText::new("SimpleEngine")
                .font(theme::bold(21.0))
                .color(color::accent()),
        );
        ui.label(
            RichText::new(format!("version {}", se_core::ENGINE_VERSION))
                .color(color::muted())
                .small(),
        );
        ui.add_space(18.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        for (page, icon, label) in [
            (Page::Home, Icon::Home, "Accueil"),
            (Page::New, Icon::Plus, "Créer un jeu"),
            (Page::Examples, Icon::Gamepad, "Exemples"),
        ] {
            if nav(ui, icon, label, self.welcome.page == page) {
                self.welcome.go(page);
            }
        }
        ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
            if nav(ui, Icon::Sliders, "Affichage", self.show_display) {
                self.show_display = !self.show_display;
            }
            if (state.project.is_some() || state.scene_path.is_some())
                && nav(ui, Icon::Undo, "Revenir au projet", false)
            {
                self.welcome.open = false;
            }
        });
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
        self.learn = old.learn;
        self.ai_link = old.ai_link;
        self.dock = old.dock;
        self.os_windows = old.os_windows;
        self.window_requests = old.window_requests;
        self.viewport_pixels = old.viewport_pixels;
        self.show_settings = old.show_settings;
        self.show_display = old.show_display;
        self.reports = old.reports;
        self.prefs = old.prefs;
        self.prefs_loaded = old.prefs_loaded;
        self.toasts = old.toasts;
        self.seen_said = old.seen_said;
        self.exit_requested = old.exit_requested;
        self.welcome.previews = old.welcome.previews;
        self.welcome.logo = old.welcome.logo;
        self.seen_project = state.project_generation;
    }
}
