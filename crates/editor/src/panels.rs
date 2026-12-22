//! Interface de l'éditeur : barre de menus, barre d'outils, panneaux ancrables, paramètres.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Color32, CornerRadius, Margin, RichText, Sense, Stroke, Ui};
use egui_dock::{DockArea, DockState, NodeIndex, TabViewer};
use se_command::{Command, EntityId, existing_ids};
use se_ecs::Name;
use se_mcp::{Permission, client_config_snippet, generate_token};
use serde_json::{Value, json};

use crate::moving::Change;
use crate::palette::{CommandPalette, GizmoTool, PaletteAction, PaletteEntry, SHORTCUTS, TABS};
use crate::placing::{AssetKind, matches};
use crate::state::{EditorState, ObjectKind, PlayMode, Severity};
use crate::theme::{self, color};
use crate::tutorial::Target;
use crate::viewport::Viewport;

mod brain;
mod cine;
mod code;
mod collab;
mod deploy;
mod destruction;
mod electric;
mod gas;
mod heat;
mod layers;
mod liquid;
mod lives;
mod matter;
mod particles;
mod pixel;
mod players;
mod profiler;
mod sky;
mod smoke_fire;
mod structure;
mod talk;
mod wind;
pub use brain::BrainPanel;
pub use cine::CinePanel;
pub use collab::CollabWindow;
pub use deploy::DeployWindow;
pub use layers::LayersPanel;
pub use lives::LivesPanel;
pub use particles::ParticlesPanel;
pub use talk::TalkPanel;
mod reflection;
pub use code::{CodePanel, GitPanel, highlight};
pub use pixel::PixelPanel;
pub use players::PlayersWindow;
pub use reflection::{ReflectionPanel, load_flow};
mod ui_editor;
pub use ui_editor::UiEditorPanel;
mod pantin;
mod patine;
mod semis;
mod workshop;
pub use pantin::PantinPanel;
pub use patine::PatinePanel;
pub use semis::SemisPanel;
pub use workshop::WorkshopPanel;
mod learn;
mod mods;
pub use mods::ModsPanel;
mod ai_link;
mod assets;
mod compat;
mod scene2d;
pub use compat::CompatWindow;
mod scene3d;
mod tutorial;
mod unsaved;
mod welcome;
pub use unsaved::{DiscardAction, ProjectAction};
pub use welcome::WelcomePage;

/// Panneaux ancrables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    /// Vue de la scène.
    Viewport,
    /// Liste des entités.
    Hierarchy,
    /// Composants de l'entité sélectionnée.
    Inspector,
    /// Messages du moteur et des scripts.
    Console,
    /// Appels MCP et commandes.
    Journal,
    /// Fichiers du projet.
    Assets,
    /// Éditeur pixel art (`.sesprite`).
    PixelArt,
    /// Temps des images, portées, GPU (phase 63).
    Profiler,
    /// Cinématiques, mode photo, replays (`.secine`, `.sereplay`).
    Cinematic,
    /// Phase 44 : déroulé des scripts écrits par l'IA.
    Reflection,
    /// Phase 23 : réglage des émetteurs de particules.
    Particles,
    /// Phase 74 : couches des matériaux (Alliage).
    Layers,
    /// Phase 67 : mini IA (entraînement, courbe, vue fantôme).
    Brains,
    /// Éditeur de code Luau (phase 58).
    Code,
    /// Git intégré (phase 58).
    Git,
    /// Éditeur visuel des écrans d'UI en jeu (`.seui`).
    UiEditor,
    /// Phase 82 : graphes de génération procédurale (Semis).
    Semis,
    /// Phase 172 : matières par graphes de nœuds (Patine).
    Patine,
    /// Phase 80 : animer un personnage (clips `.seclip`, Pantin).
    Pantin,
    /// Phase 86 : ce qui est moddable (Greffe).
    Mods,
    /// Phase 166 : créer un véhicule pièce par pièce.
    Workshop,
}

impl Tab {
    /// Tous les panneaux.
    pub const ALL: [Self; 17] = [
        Self::Viewport,
        Self::Hierarchy,
        Self::Inspector,
        Self::Console,
        Self::Journal,
        Self::Assets,
        Self::PixelArt,
        Self::Cinematic,
        Self::Reflection,
        Self::Particles,
        Self::Brains,
        Self::Code,
        Self::Git,
        Self::UiEditor,
        Self::Semis,
        Self::Patine,
        Self::Workshop,
    ];

    /// Panneau d'après son titre (sans tenir compte de la casse).
    #[must_use]
    pub fn from_title(title: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|t| t.title().eq_ignore_ascii_case(title.trim()))
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Viewport => "Viewport",
            Self::Hierarchy => "Hiérarchie",
            Self::Inspector => "Inspecteur",
            Self::Console => "Console",
            Self::Journal => "Journal IA",
            Self::Assets => "Assets",
            Self::PixelArt => "Pixel art",
            Self::Profiler => "Profileur",
            Self::Cinematic => "Cinématique",
            Self::Reflection => "Réflexion IA",
            Self::Particles => "Particules",
            Self::Layers => "Alliage",
            Self::Brains => "Instinct",
            Self::Code => "Code",
            Self::Git => "Git",
            Self::UiEditor => "Éditeur d'UI",
            Self::Semis => "Semis",
            Self::Patine => "Patine",
            Self::Pantin => "Pantin",
            Self::Mods => "Mods",
            Self::Workshop => "Atelier",
        }
    }
}

/// Disposition par défaut : Hiérarchie à gauche, Inspecteur à droite, Viewport au centre
/// avec Console / Journal IA / Assets en dessous.
#[must_use]
pub fn default_layout() -> DockState<Tab> {
    let mut dock = DockState::new(vec![
        Tab::Viewport,
        Tab::PixelArt,
        Tab::Cinematic,
        Tab::Reflection,
        Tab::Particles,
        Tab::Layers,
        Tab::Brains,
        Tab::Code,
        Tab::UiEditor,
        Tab::Semis,
        Tab::Patine,
        Tab::Pantin,
        Tab::Mods,
    ]);
    let surface = dock.main_surface_mut();
    let [center, _left] = surface.split_left(NodeIndex::root(), 0.2, vec![Tab::Hierarchy]);
    let [center, _right] = surface.split_right(center, 0.76, vec![Tab::Inspector, Tab::Workshop]);
    surface.split_below(
        center,
        0.7,
        vec![
            Tab::Console,
            Tab::Journal,
            Tab::Assets,
            Tab::Git,
            Tab::Profiler,
        ],
    );
    dock
}

/// Style des onglets aux couleurs Forge Doux.
fn dock_style(style: &egui::Style) -> egui_dock::Style {
    let mut s = egui_dock::Style::from_egui(style);
    s.dock_area_padding = Some(Margin::same(theme::PANEL_GAP as i8));
    s.main_surface_border_stroke = Stroke::NONE;
    s.separator.width = theme::PANEL_GAP;
    s.separator.color_idle = color::APP_BG;
    s.separator.color_hovered = color::ACCENT.gamma_multiply(0.5);
    s.separator.color_dragged = color::ACCENT;
    s.tab_bar.bg_fill = color::PANEL;
    s.tab_bar.corner_radius = CornerRadius {
        nw: theme::PANEL_RADIUS,
        ne: theme::PANEL_RADIUS,
        sw: 0,
        se: 0,
    };
    s.tab_bar.height = 30.0;
    s.tab.tab_body.bg_fill = color::PANEL;
    s.tab.tab_body.stroke = Stroke::new(1.0, color::BORDER);
    s.tab.tab_body.corner_radius = CornerRadius {
        nw: 0,
        ne: 0,
        sw: theme::PANEL_RADIUS,
        se: theme::PANEL_RADIUS,
    };
    s.tab.tab_body.inner_margin = Margin::same(8);
    s.tab.active.bg_fill = color::PANEL_HEADER;
    s.tab.active.text_color = color::TEXT;
    s.tab.focused.bg_fill = color::PANEL_HEADER;
    s.tab.focused.text_color = color::ACCENT;
    s.tab.inactive.bg_fill = color::PANEL;
    s.tab.inactive.text_color = color::MUTED;
    s.tab.hovered.text_color = color::TEXT;
    s.tab.hline_below_active_tab_name = true;
    s
}

#[derive(Default)]
struct TransformDrag {
    /// Entité et composant (`Transform` ou `Transform3d`) en cours de réglage.
    id: Option<(EntityId, &'static str)>,
    original: Option<Value>,
}

/// Demande faite à la boucle de fenêtres (`main.rs`) : l'interface ne voit pas winit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowRequest {
    /// Envoyer une fenêtre sur l'écran suivant (`step` = 1) ou précédent (-1) ;
    /// `tab` = `None` pour la fenêtre principale.
    MoveToScreen { tab: Option<Tab>, step: i32 },
    /// Mettre au premier plan la fenêtre du panneau détaché.
    Focus(Tab),
}

/// État de l'interface (hors moteur).
pub struct EditorUi {
    /// Panneaux détachés, chacun dans sa propre fenêtre du système (phase 57).
    pub os_windows: Vec<Tab>,
    /// Demandes pour la boucle de fenêtres, vidées à chaque image.
    pub window_requests: Vec<WindowRequest>,
    /// Fenêtre en cours de dessin : `None` = principale, sinon le panneau détaché.
    current_window: Option<Tab>,
    /// Disposition des panneaux.
    pub dock: DockState<Tab>,
    /// Fenêtre Paramètres ouverte.
    pub show_settings: bool,
    learn: learn::LearnPanel,
    ai_link: ai_link::AiLinkWindow,
    hierarchy_filter: String,
    /// Recherche de la section « Matière réelle » de l'inspecteur.
    matter: matter::MatterPicker,
    /// Recherche de la section « Liquide réel ».
    liquid: liquid::LiquidPicker,
    /// Section « Ciel et météo ».
    sky: sky::SkySection,
    /// Puissance choisie dans la section « Chaleur et feu » (W).
    heat_watts: f32,
    /// Appareil d'où part le câble en cours de pose.
    cable_from: Option<EntityId>,
    json_buffers: std::collections::HashMap<(u64, String), String>,
    /// Valeur d'origine de chaque éditeur JSON : tant que le texte n'a pas été
    /// modifié, il suit la valeur vivante (utile pendant la lecture).
    json_bases: std::collections::HashMap<(u64, String), String>,
    transform_drag: TransformDrag,
    /// Objets saisis dans le viewport, ou cadre de sélection.
    drag: Option<scene2d::SelectionDrag>,
    band: Option<scene2d::Band>,
    /// Rotation des assets posés, en degrés (R pendant le glissement).
    place_turn: f32,
    assets_filter: String,
    /// Recherche du menu « Ajouter un composant ».
    component_filter: String,
    panning: bool,
    assets_cache: Vec<PathBuf>,
    /// Révision de la liste des entités et nombre d'assets repris par la palette.
    palette_source: Option<(u64, usize)>,
    /// Lignes visibles de la Hiérarchie, et sélection déjà ramenée à l'écran.
    hierarchy_shown: std::ops::Range<usize>,
    hierarchy_selected: Option<EntityId>,
    assets_refreshed: Option<Instant>,
    copied: Option<(String, Instant)>,
    journal_view_commands: bool,
    /// Taille voulue du viewport en pixels physiques (pour le prochain rendu).
    pub viewport_pixels: (u32, u32),
    /// Place de chaque panneau dessiné à la dernière image.
    tab_rects: Vec<(Tab, egui::Rect)>,
    /// Place du viewport dans sa fenêtre (points d'écran).
    pub viewport_rect: egui::Rect,
    /// Le viewport a le focus clavier du jeu (survolé pendant la lecture).
    pub game_focus: bool,
    fps: f32,
    frame_times: std::collections::VecDeque<Instant>,
    want_frame_all: bool,
    /// Vue 3D : reprendre la caméra de la scène.
    want_scene_view: bool,
    /// Dernier projet affiché ([`EditorState::project_generation`]).
    seen_project: u64,
    /// Écran d'accueil (phase 108).
    pub welcome: WelcomePage,
    /// Panneau pixel art.
    pub pixel: PixelPanel,
    /// Fenêtre Déploiement (phase 40).
    pub deploy: DeployWindow,
    /// Fenêtre « Joueurs et plantages » (phase 164).
    pub players: PlayersWindow,
    /// Panneau cinématique.
    pub cine: CinePanel,
    /// Panneau « Réflexion IA » (phase 44).
    pub reflection: ReflectionPanel,
    /// Panneau « Particules » (phase 23).
    pub particles: ParticlesPanel,
    pub layers: LayersPanel,
    /// Panneau « Instinct » (mini IA) (phase 67).
    pub brain: BrainPanel,
    /// Panneau Code (Luau).
    pub code: CodePanel,
    /// Panneau Git.
    pub git: GitPanel,
    /// Fenêtre Collaboration (phase 58).
    pub collab: CollabWindow,
    /// Onglet « Dialogue » du panneau Instinct (phase 68).
    pub talk: TalkPanel,
    /// Instinct : vue dialogue (sinon cerveaux).
    pub brain_dialogue: bool,
    /// Onglet « Vies » du panneau Instinct (phase 163), devant les deux autres.
    pub brain_lives: bool,
    /// Vies des habitants.
    pub lives: LivesPanel,
    /// Éditeur d'UI (écrans `.seui`).
    pub ui_editor: UiEditorPanel,
    /// Panneau « Semis » (phase 82).
    pub semis: SemisPanel,
    /// Panneau « Patine » (phase 172).
    pub patine: PatinePanel,
    /// Panneau « Atelier » (phase 166).
    pub workshop: WorkshopPanel,
    /// Panneau « Pantin » (phase 80).
    pub pantin: PantinPanel,
    /// Panneau « Mods » (phase 86).
    pub mods: ModsPanel,
    /// Palette de commandes (Ctrl+K).
    pub palette: CommandPalette,
    /// Outil de transformation du viewport (Q / W / E / R).
    pub tool: GizmoTool,
    /// Fenêtre des raccourcis (F1).
    pub show_shortcuts: bool,
    /// Fenêtre « Mettre à jour le projet » (phase 157).
    pub compat: CompatWindow,
    want_frame_selection: bool,
    /// Sprite à ouvrir dans le panneau Pixel art (palette).
    pending_sprite: Option<String>,
    /// Panneau à mettre au premier plan à la prochaine image.
    pending_focus: Option<Tab>,
    /// Fenêtre « Nouvelle scène ».
    new_scene: Option<unsaved::NewSceneForm>,
    /// Action en attente de la fenêtre « modifications non enregistrées ».
    pub confirm_discard: Option<DiscardAction>,
    /// L'utilisateur a confirmé la fermeture : la boucle de fenêtres doit quitter.
    pub exit_requested: bool,
}

/// Composants dans l'ordre de l'inspecteur : position, réglages du jeu et apparence d'abord, le
/// reste par ordre alphabétique. Le nom a son propre champ.
fn inspector_order(components: &se_ecs::SerializedComponents) -> Vec<(&String, &Value)> {
    const FIRST: [&str; 7] = [
        "Transform",
        "Transform3d",
        "Data",
        "Sprite",
        "Model3d",
        "UiLabel",
        "Script",
    ];
    let mut list: Vec<_> = components.iter().filter(|(n, _)| *n != "Name").collect();
    list.sort_by_key(|(name, _)| {
        FIRST
            .iter()
            .position(|first| first == name)
            .unwrap_or(FIRST.len())
    });
    list
}

/// Couleur linéaire avec opacité.
fn color_button(ui: &mut Ui, color: &mut [f32; 4]) -> egui::Response {
    ui.horizontal(|ui| {
        ui.label("Couleur");
        let mut edited = *color;
        let r = ui.color_edit_button_rgba_unmultiplied(&mut edited);
        // egui arrondit la couleur en l'affichant : sans réglage, elle doit rester intacte.
        if r.changed() {
            *color = edited;
        }
        r
    })
    .inner
}

impl Default for EditorUi {
    fn default() -> Self {
        Self {
            os_windows: Vec::new(),
            window_requests: Vec::new(),
            current_window: None,
            dock: default_layout(),
            show_settings: false,
            learn: learn::LearnPanel::default(),
            ai_link: ai_link::AiLinkWindow::default(),
            hierarchy_filter: String::new(),
            matter: matter::MatterPicker::default(),
            liquid: liquid::LiquidPicker::default(),
            sky: sky::SkySection::default(),
            heat_watts: 1000.0,
            cable_from: None,
            json_buffers: std::collections::HashMap::new(),
            json_bases: std::collections::HashMap::new(),
            transform_drag: TransformDrag::default(),
            drag: None,
            band: None,
            place_turn: 0.0,
            assets_filter: String::new(),
            component_filter: String::new(),
            panning: false,
            assets_cache: Vec::new(),
            palette_source: None,
            hierarchy_shown: 0..0,
            hierarchy_selected: None,
            assets_refreshed: None,
            copied: None,
            journal_view_commands: false,
            viewport_pixels: (960, 540),
            tab_rects: Vec::new(),
            viewport_rect: egui::Rect::ZERO,
            game_focus: false,
            fps: 0.0,
            frame_times: std::collections::VecDeque::new(),
            want_frame_all: true,
            want_scene_view: true,
            seen_project: 0,
            welcome: WelcomePage::default(),
            pixel: PixelPanel::default(),
            deploy: DeployWindow::default(),
            players: PlayersWindow::default(),
            cine: CinePanel::default(),
            reflection: ReflectionPanel::default(),
            particles: ParticlesPanel::default(),
            layers: LayersPanel::default(),
            brain: BrainPanel::default(),
            code: CodePanel::default(),
            git: GitPanel::default(),
            collab: CollabWindow::default(),
            talk: TalkPanel::default(),
            brain_dialogue: false,
            brain_lives: false,
            lives: LivesPanel::default(),
            ui_editor: UiEditorPanel::default(),
            semis: SemisPanel::default(),
            patine: PatinePanel::default(),
            workshop: WorkshopPanel::default(),
            pantin: PantinPanel::default(),
            mods: ModsPanel::default(),
            palette: CommandPalette::default(),
            tool: GizmoTool::default(),
            show_shortcuts: false,
            compat: CompatWindow::default(),
            want_frame_selection: false,
            pending_sprite: None,
            pending_focus: None,
            new_scene: None,
            confirm_discard: None,
            exit_requested: false,
        }
    }
}

fn entity_name(state: &mut EditorState, id: EntityId) -> String {
    state
        .entity(id)
        .and_then(|e| state.engine.world.get::<Name>(e).map(|n| n.0.clone()))
        .unwrap_or_default()
}

/// Mémoire d'egui : largeur des boutons de la barre d'outils à partir de « Play ».
const TOOLBAR_AFTER: &str = "largeur_barre_lecture";

impl EditorUi {
    /// Dessine toute l'interface pour une image.
    pub fn show(&mut self, ui: &mut Ui, state: &mut EditorState, viewport: &mut Viewport) {
        state.settle_selection();
        let now = Instant::now();
        self.frame_times.push_back(now);
        while self
            .frame_times
            .front()
            .is_some_and(|t| now - *t > Duration::from_secs(1))
        {
            self.frame_times.pop_front();
        }
        self.fps = self.frame_times.len() as f32;
        self.workshop.drive_frame(ui, state, viewport);

        self.current_window = None;
        self.tab_rects.clear();
        if self.seen_project != state.project_generation {
            // Projet ouvert par l'IA (outils `create_project`, `open_project`…).
            self.project_changed(state);
        }
        if self.welcome.open {
            self.welcome_ui(ui, state);
            self.ai_link_window(ui.ctx(), state);
            self.unsaved_windows(ui.ctx(), state, viewport);
            return;
        }
        self.shortcuts(ui, state, viewport);
        egui::Panel::top("menubar")
            .frame(
                egui::Frame::new()
                    .fill(color::APP_BG)
                    .inner_margin(Margin::symmetric(8, 4)),
            )
            .show(ui, |ui| self.menubar(ui, state, viewport));
        egui::Panel::top("toolbar")
            .frame(
                egui::Frame::new()
                    .fill(color::APP_BG)
                    .inner_margin(Margin::symmetric(8, 2)),
            )
            .show(ui, |ui| self.toolbar(ui, state));
        egui::Panel::bottom("statusbar")
            .frame(
                egui::Frame::new()
                    .fill(color::APP_BG)
                    .inner_margin(Margin::symmetric(10, 3)),
            )
            .show(ui, |ui| self.statusbar(ui, state));
        self.tutorial_panel(ui, state);
        self.learn_panel(ui, state);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(color::APP_BG))
            .show(ui, |ui| {
                let style = dock_style(ui.style());
                let mut dock = std::mem::replace(&mut self.dock, DockState::new(vec![]));
                let mut viewer = Viewer {
                    ui_state: self,
                    state,
                    viewport,
                };
                DockArea::new(&mut dock)
                    .style(style)
                    .show_close_buttons(false)
                    .show_add_buttons(false)
                    .show_leaf_close_all_buttons(false)
                    .show_leaf_collapse_buttons(false)
                    .show_inside(ui, &mut viewer);
                if std::mem::take(&mut self.pixel.focus_tab)
                    && let Some(path) = dock.find_tab(&Tab::PixelArt)
                {
                    let _ = dock.set_active_tab(path);
                }
                self.dock = dock;
            });
        if let Some(tab) = self.pending_focus.take() {
            self.focus_tab(tab);
        }
        if self.show_settings {
            self.settings_window(ui.ctx(), state);
        }
        self.ai_link_window(ui.ctx(), state);
        self.deploy.show(ui.ctx(), state);
        self.players.show(ui.ctx(), state);
        self.collab.show(ui.ctx(), state);
        if self.show_shortcuts {
            self.shortcuts_window(ui.ctx());
        }
        self.compat_window(ui.ctx(), state);
        self.new_scene_window(ui.ctx(), state);
        self.unsaved_windows(ui.ctx(), state, viewport);
        if self.palette.open {
            let source = (state.outline().revision(), self.assets_cache.len());
            if self.palette_source != Some(source) {
                let entries = self.palette_entries(state);
                self.palette.set_entries(entries);
                self.palette_source = Some((source.0, self.assets_cache.len()));
            }
            if let Some(action) = self.palette.show(ui.ctx()) {
                self.run(action, state);
            }
        }
    }

    /// Dessine un panneau détaché dans sa propre fenêtre (phase 57). Les raccourcis courants
    /// marchent aussi depuis cette fenêtre ; Ctrl+Maj+D ramène le panneau.
    pub fn show_window(
        &mut self,
        ui: &mut Ui,
        state: &mut EditorState,
        viewport: &mut Viewport,
        tab: Tab,
    ) {
        self.current_window = Some(tab);
        self.shortcuts(ui, state, viewport);
        egui::Panel::bottom("window_status")
            .frame(
                egui::Frame::new()
                    .fill(color::APP_BG)
                    .inner_margin(Margin::symmetric(10, 3)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(
                            "Ctrl+Maj+D : ramener · Ctrl+Maj+→ / ← : changer d'écran",
                        )
                        .color(color::MUTED)
                        .small(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Ramener dans l'éditeur").clicked() {
                            self.attach(tab);
                        }
                    });
                });
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(color::PANEL)
                    .inner_margin(Margin::same(8)),
            )
            .show(ui, |ui| {
                let mut viewer = Viewer {
                    ui_state: self,
                    state,
                    viewport,
                };
                let mut tab = tab;
                if viewer.scroll_bars(&tab)[1] {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| viewer.ui(ui, &mut tab));
                } else {
                    viewer.ui(ui, &mut tab);
                }
            });
        self.current_window = None;
    }

    /// Entrées de la palette : commandes fixes, entités de la scène, fichiers ouvrables.
    fn palette_entries(&mut self, state: &mut EditorState) -> Vec<PaletteEntry> {
        let mut entries = crate::palette::base_entries();
        for crate::outline::Row { id, .. } in state.outline().rows().to_vec() {
            let name = entity_name(state, id);
            entries.push(PaletteEntry {
                label: format!(
                    "Entité : {} #{id}",
                    if name.is_empty() { "(sans nom)" } else { &name }
                ),
                group: "Entité",
                shortcut: "",
                action: PaletteAction::Select(id),
            });
        }
        if self.assets_cache.is_empty() {
            self.assets_cache = list_files(&state.assets_root);
        }
        for path in &self.assets_cache {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if matches!(ext, "sescene" | "sesprite") {
                let rel = path
                    .strip_prefix(&state.assets_root)
                    .map(|p| p.display().to_string().replace('\\', "/"))
                    .unwrap_or_default();
                entries.push(PaletteEntry {
                    label: format!("Ouvrir : {rel}"),
                    group: "Asset",
                    shortcut: "",
                    action: PaletteAction::Open(path.clone()),
                });
            }
        }
        entries
    }

    /// Exécute une action de la palette ou d'un raccourci.
    pub fn run(&mut self, action: PaletteAction, state: &mut EditorState) {
        match action {
            PaletteAction::Welcome => self.welcome.show(),
            PaletteAction::MakeMultiplayer => self.make_multiplayer(state),
            PaletteAction::PlayMultiplayer => self.play_multiplayer(state),
            PaletteAction::NewScene => self.request_discard(DiscardAction::NewScene, state),
            PaletteAction::Save => state.save_scene(),
            PaletteAction::Undo => state.undo(),
            PaletteAction::Redo => state.redo(),
            PaletteAction::Delete => state.delete_selected(),
            PaletteAction::Duplicate => state.duplicate_selected(),
            PaletteAction::SelectAll => state.select_everything(),
            PaletteAction::Group => {
                let ids = state.selection();
                if let Err(e) = state.group(&ids, "groupe") {
                    state.say(Severity::Warn, e);
                }
            }
            PaletteAction::Ungroup => {
                let ids = state.selection();
                if let Err(e) = state.ungroup(&ids) {
                    state.say(Severity::Warn, e);
                }
            }
            PaletteAction::DropDown => {
                let ids = state.selection();
                state.drop_down(&ids);
            }
            PaletteAction::NewEntity => {
                // Le viewport n'est pas accessible ici : au centre de la scène.
                let kind = if client::view3d::has_3d(&mut state.engine.world) {
                    ObjectKind::Cube
                } else {
                    ObjectKind::Square
                };
                state.create_object(kind, glam::DVec3::ZERO);
            }
            PaletteAction::Frame => self.want_frame_all = true,
            PaletteAction::FrameSelection => self.want_frame_selection = true,
            PaletteAction::ResetLayout => {
                self.os_windows.clear();
                self.dock = default_layout();
            }
            PaletteAction::Focus(tab) => self.focus_tab(tab),
            PaletteAction::Detach(tab) => self.detach(tab),
            PaletteAction::Attach(tab) => self.attach(tab),
            PaletteAction::DetachActive => match self.current_window {
                Some(tab) => self.attach(tab),
                None => {
                    if let Some((_, tab)) = self.dock.find_active_focused() {
                        let tab = *tab;
                        self.detach(tab);
                    }
                }
            },
            PaletteAction::MoveScreen(step) => {
                self.window_requests.push(WindowRequest::MoveToScreen {
                    tab: self.current_window,
                    step,
                });
            }
            PaletteAction::Play => self.play(state),
            PaletteAction::Pause => state.pause(),
            PaletteAction::Step => state.step(1),
            PaletteAction::Stop => state.stop(),
            PaletteAction::Build => state.build(),
            PaletteAction::Settings => self.show_settings = true,
            PaletteAction::Collisions => {
                se_physics::CollisionView::toggle(&mut state.engine.world);
            }
            PaletteAction::Learn => self.open_learn(),
            PaletteAction::Help(id) => self.open_help(id),
            PaletteAction::Guide(id) => self.open_guide(id, state),
            PaletteAction::AiAssistant => self.open_ai_assistant(),
            PaletteAction::Shortcuts => self.show_shortcuts = !self.show_shortcuts,
            PaletteAction::Tool(tool) => self.tool = tool,
            PaletteAction::Select(id) => {
                state.select([id]);
                self.want_frame_selection = true;
            }
            PaletteAction::Open(path) => {
                if path.extension().is_some_and(|e| e == "sesprite") {
                    let rel = path
                        .strip_prefix(&state.assets_root)
                        .map(|p| p.display().to_string().replace('\\', "/"))
                        .unwrap_or_default();
                    self.pending_sprite = Some(rel);
                } else {
                    self.request_discard(DiscardAction::Open(path), state);
                }
            }
        }
    }

    /// Affiche un panneau (le recrée à droite s'il a été fermé).
    /// Met `tab` dans sa propre fenêtre du système (la boucle de fenêtres l'ouvre). Le
    /// panneau quitte la disposition principale ; déjà détaché, sa fenêtre passe devant.
    pub fn detach(&mut self, tab: Tab) {
        if self.os_windows.contains(&tab) {
            self.window_requests.push(WindowRequest::Focus(tab));
            return;
        }
        if let Some(path) = self.dock.find_tab(&tab) {
            let _ = self.dock.remove_tab(path);
        }
        self.os_windows.push(tab);
    }

    /// Ramène un panneau détaché dans la fenêtre principale (sa fenêtre se ferme).
    pub fn attach(&mut self, tab: Tab) {
        let before = self.os_windows.len();
        self.os_windows.retain(|t| *t != tab);
        if self.os_windows.len() != before && self.dock.find_tab(&tab).is_none() {
            self.dock.push_to_first_leaf(tab);
        }
    }

    /// Place du panneau `tab` dans la fenêtre principale, `None` s'il n'est pas visible.
    #[must_use]
    pub fn tab_rect(&self, tab: Tab) -> Option<egui::Rect> {
        self.tab_rects
            .iter()
            .find(|(t, _)| *t == tab)
            .map(|(_, rect)| *rect)
    }

    fn focus_tab(&mut self, tab: Tab) {
        if self.os_windows.contains(&tab) {
            self.window_requests.push(WindowRequest::Focus(tab));
            return;
        }
        match self.dock.find_tab(&tab) {
            Some(path) => {
                let _ = self.dock.set_active_tab(path);
            }
            None => self.dock.push_to_first_leaf(tab),
        }
    }

    fn shortcuts_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_shortcuts;
        egui::Window::new("Raccourcis clavier")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .vscroll(true)
            .default_height(620.0)
            .max_height(620.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(460.0)
            .show(ctx, |ui| {
                let middle = SHORTCUTS
                    .iter()
                    .position(|(_, _, group)| *group == "Viewport")
                    .unwrap_or(SHORTCUTS.len());
                let (left, right) = SHORTCUTS.split_at(middle);
                ui.horizontal_top(|ui| {
                    shortcut_list(ui, "shortcuts_left", left);
                    ui.add_space(24.0);
                    shortcut_list(ui, "shortcuts_right", right);
                });
            });
        self.show_shortcuts = open;
    }

    #[allow(clippy::too_many_lines)]
    fn shortcuts(&mut self, ui: &mut Ui, state: &mut EditorState, viewport: &mut Viewport) {
        // Ctrl+K / Ctrl+Maj+P / Ctrl+P : palette, même pendant une saisie.
        let palette = ui.input_mut(|i| {
            i.consume_key(egui::Modifiers::COMMAND, egui::Key::K)
                || i.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::P,
                )
                || i.consume_key(egui::Modifiers::COMMAND, egui::Key::P)
        });
        if palette {
            if self.palette.open {
                self.palette.open = false;
            } else {
                self.palette.open_with("");
            }
            return;
        }
        // Seule une saisie de texte bloque les raccourcis (un bouton focalisé au clavier, non).
        let typing = ui.ctx().egui_wants_keyboard_input();
        if typing || self.palette.open {
            return;
        }
        let placing = egui::DragAndDrop::has_payload_of_type::<assets::AssetDrag>(ui.ctx());
        let keys = ui.input(|i| {
            let cmd = i.modifiers.command;
            let shift = i.modifiers.shift;
            let k = |key| i.key_pressed(key);
            // Touches de position (outils, panneaux) : touche physique, comme Unity / Godot.
            // En AZERTY, les outils sont donc sous A Z E R et Ctrl+1 marche sans Maj.
            let phys = |key: egui::Key| {
                i.events.iter().any(|e| {
                    matches!(e, egui::Event::Key { physical_key: Some(p), pressed: true, repeat: false, .. } if *p == key)
                })
            };
            let tab = [
                egui::Key::Num1,
                egui::Key::Num2,
                egui::Key::Num3,
                egui::Key::Num4,
                egui::Key::Num5,
                egui::Key::Num6,
                egui::Key::Num7,
                egui::Key::Num8,
            ]
            .iter()
            .position(|key| cmd && phys(*key));
            // Ctrl+flèches : réservé aux fenêtres (Ctrl+Maj+→ / ← : écran suivant / précédent).
            let nudge = if cmd {
                (0, 0)
            } else {
                (
                    i32::from(k(egui::Key::ArrowRight)) - i32::from(k(egui::Key::ArrowLeft)),
                    i32::from(k(egui::Key::ArrowUp)) - i32::from(k(egui::Key::ArrowDown)),
                )
            };
            let mut actions = Vec::new();
            let mut push = |cond: bool, a: PaletteAction| {
                if cond {
                    actions.push(a);
                }
            };
            push(cmd && !shift && k(egui::Key::Z), PaletteAction::Undo);
            push(cmd && (k(egui::Key::Y) || (shift && k(egui::Key::Z))), PaletteAction::Redo);
            push(cmd && k(egui::Key::S), PaletteAction::Save);
            push(cmd && k(egui::Key::N), PaletteAction::NewScene);
            push(cmd && k(egui::Key::B), PaletteAction::Build);
            push(cmd && !shift && k(egui::Key::D), PaletteAction::Duplicate);
            push(cmd && shift && k(egui::Key::D), PaletteAction::DetachActive);
            push(cmd && shift && k(egui::Key::ArrowRight), PaletteAction::MoveScreen(1));
            push(cmd && shift && k(egui::Key::ArrowLeft), PaletteAction::MoveScreen(-1));
            push(cmd && k(egui::Key::Comma), PaletteAction::Settings);
            push(k(egui::Key::Delete), PaletteAction::Delete);
            push(cmd && k(egui::Key::A), PaletteAction::SelectAll);
            push(cmd && !shift && k(egui::Key::G), PaletteAction::Group);
            push(cmd && shift && k(egui::Key::G), PaletteAction::Ungroup);
            push(k(egui::Key::End), PaletteAction::DropDown);
            push(k(egui::Key::Insert), PaletteAction::NewEntity);
            push(!cmd && !shift && k(egui::Key::F), PaletteAction::Frame);
            push(!cmd && shift && k(egui::Key::F), PaletteAction::FrameSelection);
            push(k(egui::Key::F1), PaletteAction::Shortcuts);
            push(k(egui::Key::F9), PaletteAction::Collisions);
            push(!shift && k(egui::Key::F5), PaletteAction::Play);
            push(shift && k(egui::Key::F5), PaletteAction::Stop);
            push(k(egui::Key::F6), PaletteAction::Pause);
            push(k(egui::Key::F7), PaletteAction::Step);
            push(!cmd && phys(egui::Key::Q), PaletteAction::Tool(GizmoTool::Select));
            push(!cmd && phys(egui::Key::W), PaletteAction::Tool(GizmoTool::Move));
            push(!cmd && phys(egui::Key::E), PaletteAction::Tool(GizmoTool::Rotate));
            // R tourne l'asset tenu à la souris.
            push(!cmd && !placing && phys(egui::Key::R), PaletteAction::Tool(GizmoTool::Scale));
            if let Some(t) = tab {
                actions.push(PaletteAction::Focus(TABS[t]));
            }
            let cycle = i32::from(k(egui::Key::PageDown)) - i32::from(k(egui::Key::PageUp));
            (actions, nudge, shift, k(egui::Key::Escape), cycle)
        });
        let (actions, nudge, fine, escape, cycle) = keys;
        if state.mode() == PlayMode::Playing && self.game_focus {
            // Les touches vont au jeu, sauf F5 / Maj+F5 (arrêt).
            if actions
                .iter()
                .any(|a| matches!(a, PaletteAction::Play | PaletteAction::Stop))
            {
                state.stop();
            }
            return;
        }
        for action in actions {
            self.run(action, state);
        }
        if escape {
            state.selected = None;
        }
        if cycle != 0 {
            let ids = existing_ids(&mut state.engine.world);
            if !ids.is_empty() {
                let pos = state
                    .selected
                    .and_then(|s| ids.iter().position(|i| *i == s));
                let back = cycle < 0;
                let next = match (pos, back) {
                    (None, _) => 0,
                    (Some(p), false) => (p + 1) % ids.len(),
                    (Some(p), true) => (p + ids.len() - 1) % ids.len(),
                };
                state.selected = Some(ids[next]);
            }
        }
        if nudge != (0, 0) && state.mode() != PlayMode::Playing {
            self.nudge(state, nudge, fine);
        }
        let _ = viewport;
    }

    /// Flèches : déplace, tourne ou redimensionne la sélection selon l'outil (une commande
    /// annulable). En 3D : droite / gauche sur X, haut / bas sur Z.
    fn nudge(&mut self, state: &mut EditorState, (dx, dy): (i32, i32), fine: bool) {
        let Some(id) = state.selected else { return };
        let (dx, dy) = (dx as f32, dy as f32);
        let entity = state.entity(id);
        let solid =
            entity.is_some_and(|e| state.engine.world.get::<se_ecs::Transform3d>(e).is_some());
        let mut change = Change::default();
        let label = match self.tool {
            GizmoTool::Select | GizmoTool::Move => {
                let step = if fine { 1.0 } else { 0.1 };
                change.by = if solid {
                    glam::Vec3::new(dx, 0.0, -dy).as_dvec3() * step
                } else {
                    glam::Vec3::new(dx, dy, 0.0).as_dvec3() * step
                };
                "déplacer"
            }
            GizmoTool::Rotate => {
                let step = if fine { 1.0 } else { 15.0 };
                change.turn = if solid { dx - dy } else { dy - dx } * step;
                "tourner"
            }
            GizmoTool::Scale => {
                let step = if fine { 0.01 } else { 0.1 };
                // En 2D, gauche / droite : X seul.
                change.scale = if solid || dy != 0.0 {
                    glam::Vec3::splat(1.0 + if solid { dx + dy } else { dy } * step)
                } else {
                    glam::Vec3::new(1.0 + dx * step, 1.0, 1.0)
                };
                "redimensionner"
            }
        };
        let ids = state.selection();
        state.change_places(&ids, &change, label);
    }

    fn menubar(&mut self, ui: &mut Ui, state: &mut EditorState, viewport: &mut Viewport) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.label(RichText::new("SimpleEngine").color(color::ACCENT).strong());
            ui.add_space(8.0);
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
                    state.save_scene();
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
                if ui.button("Collaboration…").clicked() {
                    self.collab.open = true;
                    ui.close();
                }
                ui.label(
                    RichText::new("Ouvrir : double-clic dans Assets")
                        .color(color::MUTED)
                        .small(),
                );
            });
            tutorial::spotlight(ui.ctx(), state, Target::File, &file.response);
            ui.menu_button("Édition", |ui| {
                if ui.button("Annuler        Ctrl+Z").clicked() {
                    state.undo();
                    ui.close();
                }
                if ui.button("Rétablir        Ctrl+Y").clicked() {
                    state.redo();
                    ui.close();
                }
                if ui.button("Supprimer l'entité   Suppr").clicked() {
                    state.delete_selected();
                    ui.close();
                }
                if ui.button("Dupliquer l'entité   Ctrl+D").clicked() {
                    state.duplicate_selected();
                    ui.close();
                }
            });
            ui.menu_button("Affichage", |ui| {
                if ui.button("Cadrer la scène        F").clicked() {
                    self.want_frame_all = true;
                    ui.close();
                }
                if ui.button("Réinitialiser la disposition").clicked() {
                    self.dock = default_layout();
                    ui.close();
                }
            });
            ui.menu_button("Fenêtre", |ui| {
                for (i, tab) in TABS.iter().enumerate() {
                    if ui
                        .add(
                            egui::Button::new(tab.title()).shortcut_text(format!("Ctrl+{}", i + 1)),
                        )
                        .clicked()
                    {
                        self.focus_tab(*tab);
                        ui.close();
                    }
                }
                ui.separator();
                ui.menu_button("Détacher dans une fenêtre", |ui| {
                    for tab in TABS {
                        if ui.add(egui::Button::new(tab.title())).clicked() {
                            self.run(PaletteAction::Detach(tab), state);
                            ui.close();
                        }
                    }
                });
            });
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
            ui.menu_button("Paramètres", |ui| {
                if ui.button("IA (MCP)…").clicked() {
                    self.show_settings = true;
                    ui.close();
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.ai_pill(ui, state);
            });
        });
        let _ = viewport;
    }

    fn toolbar(&mut self, ui: &mut Ui, state: &mut EditorState) {
        ui.horizontal(|ui| {
            let undo_hint = state
                .history
                .next_undo_source()
                .map(|s| format!("Annuler ({s})"))
                .unwrap_or_else(|| "Rien à annuler".into());
            let undo = ui
                .add_enabled(state.history.undo_len() > 0, egui::Button::new("Annuler"))
                .on_hover_text(undo_hint);
            tutorial::spotlight(ui.ctx(), state, Target::Undo, &undo);
            if undo.clicked() {
                state.undo();
            }
            if ui
                .add_enabled(state.history.redo_len() > 0, egui::Button::new("Rétablir"))
                .on_hover_text("Rétablir")
                .clicked()
            {
                state.redo();
            }
            ui.separator();
            for tool in GizmoTool::ALL {
                if ui
                    .add(egui::Button::selectable(self.tool == tool, tool.label()))
                    .on_hover_text(format!("Outil {} ({})", tool.label(), tool.key()))
                    .clicked()
                {
                    self.tool = tool;
                }
            }
            scene2d::snap_menu(ui, state);
            if ui
                .add(egui::Button::new("Ctrl+K"))
                .on_hover_text("Palette de commandes")
                .clicked()
            {
                self.palette.open_with("");
            }
            let mode = state.mode();
            // Lecture au milieu, sans pousser les derniers boutons hors de la fenêtre.
            let width = ui.available_width();
            let after = ui.data(|d| d.get_temp::<f32>(egui::Id::unique(TOOLBAR_AFTER)));
            let gap = (width / 2.0 - 170.0).min(width - after.unwrap_or(width) - 16.0);
            ui.add_space(gap.max(0.0));
            let start = ui.cursor().left();
            let play_label = if mode == PlayMode::Playing {
                "En cours…"
            } else {
                "Play"
            };
            let play = theme::accent_button(ui, play_label);
            tutorial::spotlight(ui.ctx(), state, Target::Play, &play);
            if mode != PlayMode::Playing && play.on_hover_text("F5").clicked() {
                self.play(state);
            }
            if ui
                .add_enabled(mode == PlayMode::Playing, egui::Button::new("Pause"))
                .clicked()
            {
                state.pause();
            }
            if ui.button("Step").on_hover_text("Un tick (50 ms)").clicked() {
                state.step(1);
            }
            let stop = ui
                .add_enabled(mode != PlayMode::Edit, egui::Button::new("Stop"))
                .on_hover_text("Arrête et restaure la scène d'avant Play");
            tutorial::spotlight(ui.ctx(), state, Target::Stop, &stop);
            if stop.clicked() {
                state.stop();
            }
            let online = state
                .project
                .as_ref()
                .is_some_and(|p| p.settings.multiplayer.is_some());
            if state.multiplayer_running() {
                let stop = ui
                    .button("Arrêter la partie")
                    .on_hover_text("Ferme les fenêtres de jeu et le serveur local");
                tutorial::spotlight(ui.ctx(), state, Target::Together, &stop);
                if stop.clicked() {
                    state.stop_multiplayer();
                }
            } else if online {
                let together = ui.button("Jouer à plusieurs").on_hover_text(
                    "Enregistre la scène, lance le serveur sur cet ordinateur et ouvre deux \
                     fenêtres de jeu",
                );
                tutorial::spotlight(ui.ctx(), state, Target::Together, &together);
                if together.clicked() {
                    self.play_multiplayer(state);
                }
            }
            ui.separator();
            let building = state.build_running();
            let build = ui
                .add_enabled(
                    !building,
                    egui::Button::new(if building { "Build…" } else { "Build" }),
                )
                .on_hover_text(
                    "Build de distribution (runtime sans éditeur ni MCP + data.sepak) \
                     dans dist/ ; le résultat s'affiche dans la console",
                );
            tutorial::spotlight(ui.ctx(), state, Target::Build, &build);
            if build.clicked() {
                state.build();
            }
            if ui
                .add_enabled(!building, egui::Button::new("Build web"))
                .on_hover_text(
                    "Version navigateur (WebGPU, WebGL2 en secours) dans dist/web : \
                     index.html + client wasm, à servir en HTTP ; les joueurs navigateur \
                     rejoignent un serveur dont la section [web] est ouverte",
                )
                .clicked()
            {
                state.build_web();
            }
            if ui
                .add_enabled(!building, egui::Button::new("Build Android"))
                .on_hover_text(
                    "Application pour téléphone et tablette : un fichier .apk signé dans \
                     dist/android, à ouvrir sur le téléphone pour l'installer. Commandes \
                     tactiles : assets/touch.toml, sinon les boutons de manette du jeu",
                )
                .clicked()
            {
                state.build_android();
            }
            let deploying = state
                .deploy_status()
                .is_some_and(|s| s.phase == se_deploy::DeployPhase::Running);
            if ui
                .button(if deploying {
                    "Déployer…"
                } else {
                    "Déployer"
                })
                .on_hover_text(
                    "Met le serveur de jeu en ligne (Docker local ou distant, SSH + systemd) \
                     selon la cible .sedeploy du projet ; étapes et journal dans la fenêtre",
                )
                .clicked()
            {
                self.deploy.open();
            }
            let used = ui.min_rect().right() - start;
            if after != Some(used) {
                ui.data_mut(|d| d.insert_temp(egui::Id::unique(TOOLBAR_AFTER), used));
                ui.ctx().request_repaint();
            }
        });
    }

    /// Lance le jeu et montre la vue, même depuis l'onglet Code.
    fn play(&mut self, state: &mut EditorState) {
        state.play();
        self.focus_tab(Tab::Viewport);
    }

    fn make_multiplayer(&mut self, state: &mut EditorState) {
        match state.make_multiplayer(None, false) {
            Ok(message) => state.say(Severity::Info, message),
            Err(e) => state.say(Severity::Error, e),
        }
        self.focus_tab(Tab::Console);
    }

    fn play_multiplayer(&mut self, state: &mut EditorState) {
        match state.play_multiplayer(crate::multiplayer::DEFAULT_PLAYERS) {
            Ok(message) => state.say(Severity::Info, message),
            Err(e) => {
                state.say(Severity::Error, e);
                self.focus_tab(Tab::Console);
            }
        }
    }

    fn statusbar(&mut self, ui: &mut Ui, state: &mut EditorState) {
        ui.horizontal(|ui| {
            let mono = |t: String| RichText::new(t).monospace().color(color::MUTED).size(11.5);
            let scene = state
                .scene_path
                .as_ref()
                .map(|p| {
                    p.strip_prefix(&state.assets_root)
                        .unwrap_or(p)
                        .display()
                        .to_string()
                })
                .unwrap_or_else(|| "scène sans titre".into());
            ui.label(mono(scene));
            ui.separator();
            let count = state.entity_count();
            ui.label(mono(se_command::count(count, "entité")));
            ui.separator();
            ui.label(mono(format!("tick {}", state.engine.tick_count())));
            ui.separator();
            let mode = match state.mode() {
                PlayMode::Edit => "édition",
                PlayMode::Playing => "lecture",
                PlayMode::Paused => "pause",
            };
            ui.label(mono(mode.into()));
            if self.game_focus && state.mode() == PlayMode::Playing {
                ui.label(
                    RichText::new("· clavier → jeu")
                        .color(color::ACCENT)
                        .size(11.5),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(mono(format!("{:.0} FPS", self.fps)));
            });
        });
    }

    fn settings_window(&mut self, ctx: &egui::Context, state: &mut EditorState) {
        let mut open = true;
        egui::Window::new("Paramètres — IA (MCP)")
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .default_width(560.0)
            .show(ctx, |ui| self.settings_ui(ui, state));
        self.show_settings = open;
    }

    fn settings_ui(&mut self, ui: &mut Ui, state: &mut EditorState) {
        theme::section(ui, "Serveur");
        ui.horizontal(|ui| {
            ui.checkbox(&mut state.mcp_config.enabled, "Serveur MCP activé");
            ui.add_space(12.0);
            ui.label("Port");
            ui.add(egui::DragValue::new(&mut state.mcp_config.port).range(1024..=65535));
            ui.label(
                RichText::new("sur 127.0.0.1 uniquement")
                    .color(color::MUTED)
                    .small(),
            );
        });
        match (state.mcp_url(), &state.mcp_error) {
            (Some(url), _) => {
                ui.label(
                    RichText::new(format!("● actif : {url}"))
                        .color(color::OK)
                        .monospace(),
                );
            }
            (None, Some(e)) => {
                ui.label(RichText::new(format!("● {e}")).color(color::ERROR));
            }
            (None, None) => {
                ui.label(RichText::new("● arrêté").color(color::MUTED));
            }
        }
        ui.add_space(8.0);
        theme::section(ui, "Clients autorisés");
        let mut remove = None;
        for (index, client) in state.mcp_config.clients.iter_mut().enumerate() {
            egui::Frame::new()
                .fill(color::PANEL_HEADER)
                .stroke(Stroke::new(1.0, color::BORDER))
                .corner_radius(CornerRadius::same(theme::CONTROL_RADIUS))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Nom");
                        ui.add(egui::TextEdit::singleline(&mut client.name).desired_width(140.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Retirer").clicked() {
                                remove = Some(index);
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label("Jeton");
                        let masked = format!(
                            "{}…{}",
                            client.token.get(..6).unwrap_or(""),
                            client
                                .token
                                .get(client.token.len().saturating_sub(4)..)
                                .unwrap_or("")
                        );
                        ui.label(RichText::new(masked).monospace().color(color::MUTED));
                        if ui.small_button("Copier").clicked() {
                            ui.ctx().copy_text(client.token.clone());
                            self.copied = Some(("jeton copié".into(), Instant::now()));
                        }
                        if ui.small_button("Régénérer").clicked() {
                            client.token = generate_token();
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Permissions");
                        for p in Permission::ALL {
                            let mut on = client.permissions.contains(&p);
                            if ui.checkbox(&mut on, p.as_str()).changed() {
                                if on {
                                    client.permissions.push(p);
                                    client.permissions.sort();
                                } else {
                                    client.permissions.retain(|x| *x != p);
                                }
                            }
                        }
                    });
                });
            ui.add_space(4.0);
        }
        if let Some(i) = remove {
            state.mcp_config.clients.remove(i);
        }
        if ui.button("+ Ajouter un client").clicked() {
            state.mcp_config.clients.push(se_mcp::ClientEntry {
                name: format!("client-{}", state.mcp_config.clients.len() + 1),
                token: generate_token(),
                permissions: vec![Permission::Read],
            });
        }
        ui.add_space(8.0);
        theme::section(ui, "Copier la config");
        let url = format!("http://127.0.0.1:{}/mcp", state.mcp_config.port);
        if let Some(client) = state.mcp_config.clients.first() {
            ui.horizontal(|ui| {
                for (label, kind) in [
                    ("Claude Code", "claude-code"),
                    ("Codex", "codex"),
                    ("LM Studio", "lmstudio"),
                ] {
                    if ui.button(label).clicked() {
                        ui.ctx()
                            .copy_text(client_config_snippet(kind, &url, &client.token));
                        self.copied = Some((format!("config {label} copiée"), Instant::now()));
                    }
                }
            });
            ui.label(
                RichText::new(format!("pour le client « {} »", client.name))
                    .color(color::MUTED)
                    .small(),
            );
        }
        if let Some((msg, at)) = &self.copied
            && at.elapsed() < Duration::from_secs(3)
        {
            ui.label(RichText::new(format!("✓ {msg}")).color(color::OK));
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if theme::accent_button(ui, "Enregistrer et appliquer").clicked() {
                state.save_mcp_config();
            }
            ui.label(
                RichText::new(state.mcp_config_path.display().to_string())
                    .monospace()
                    .color(color::MUTED)
                    .small(),
            );
        });
    }
}

struct Viewer<'a> {
    ui_state: &'a mut EditorUi,
    state: &'a mut EditorState,
    viewport: &'a mut Viewport,
}

impl TabViewer for Viewer<'_> {
    type Tab = Tab;

    fn title(&mut self, tab: &mut Tab) -> egui::WidgetText {
        tab.title().into()
    }

    fn id(&mut self, tab: &mut Tab) -> egui::Id {
        egui::Id::unique(("editor-tab", tab.title()))
    }

    fn ui(&mut self, ui: &mut Ui, tab: &mut Tab) {
        if let Some(rel) = self.ui_state.pending_sprite.take() {
            self.pixel_open(&rel);
            self.ui_state.pixel.focus_tab = true;
        }
        self.ui_state.tab_rects.push((*tab, ui.clip_rect()));
        match tab {
            Tab::Viewport => self.viewport_ui(ui),
            Tab::Hierarchy => self.hierarchy_ui(ui),
            Tab::Inspector => self.inspector_ui(ui),
            Tab::Console => self.console_ui(ui),
            Tab::Journal => self.journal_ui(ui),
            Tab::Assets => self.assets_ui(ui),
            Tab::PixelArt => self.pixel_ui(ui),
            Tab::Profiler => self.profiler_ui(ui),
            Tab::Cinematic => self.cine_ui(ui),
            Tab::Reflection => self.reflection_ui(ui),
            Tab::Particles => self.particles_ui(ui),
            Tab::Layers => self.layers_ui(ui),
            Tab::Code => self.code_ui(ui),
            Tab::Git => self.git_ui(ui),
            Tab::UiEditor => self.ui_editor_ui(ui),
            Tab::Semis => self.semis_ui(ui),
            Tab::Patine => self.patine_ui(ui),
            Tab::Pantin => self.pantin_ui(ui),
            Tab::Mods => self.mods_ui(ui),
            Tab::Workshop => self.workshop_ui(ui),
            Tab::Brains => {
                ui.horizontal(|ui| {
                    let u = &mut self.ui_state;
                    for (label, dialogue, lives) in [
                        ("Cerveaux", false, false),
                        ("Dialogue", true, false),
                        ("Vies", false, true),
                    ] {
                        let on = (u.brain_dialogue, u.brain_lives) == (dialogue, lives);
                        if ui.selectable_label(on, label).clicked() {
                            (u.brain_dialogue, u.brain_lives) = (dialogue, lives);
                        }
                    }
                });
                if self.ui_state.brain_lives {
                    self.lives_ui(ui);
                } else if self.ui_state.brain_dialogue {
                    self.talk_ui(ui);
                } else {
                    self.brain_ui(ui);
                }
            }
        }
    }

    fn on_tab_button(&mut self, tab: &mut Tab, response: &egui::Response) {
        let target = match tab {
            Tab::Code => Target::Code,
            Tab::Hierarchy => Target::Hierarchy,
            Tab::Inspector => Target::Inspector,
            _ => return,
        };
        tutorial::spotlight(&response.ctx, self.state, target, response);
    }

    fn is_closeable(&self, _tab: &Tab) -> bool {
        false
    }

    fn scroll_bars(&self, tab: &Tab) -> [bool; 2] {
        match tab {
            Tab::Viewport | Tab::PixelArt | Tab::Code | Tab::Git => [false, false],
            _ => [false, true],
        }
    }
}

impl Viewer<'_> {
    fn viewport_ui(&mut self, ui: &mut Ui) {
        let rect = ui.available_rect_before_wrap();
        let ppp = ui.ctx().pixels_per_point();
        self.ui_state.viewport_pixels = (
            (rect.width() * ppp).round().max(1.0) as u32,
            (rect.height() * ppp).round().max(1.0) as u32,
        );
        self.ui_state.viewport_rect = rect;
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(4), color::VIEWPORT);
        if let Some(id) = self.viewport.texture_id {
            painter.image(
                id,
                rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        let playing = self.state.mode() == PlayMode::Playing;
        self.ui_state.game_focus = playing && response.hovered();
        self.state.game.size = self.ui_state.viewport_pixels;
        if playing && let Some(pos) = response.hover_pos() {
            let scale = ui.pixels_per_point();
            let clicked = response.clicked();
            let moved = ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
            self.state.game.click |= clicked;
            if clicked || moved {
                let p = (pos - rect.min) * scale;
                self.state.game.pointer = Some(glam::Vec2::new(p.x, p.y));
            }
        }
        self.mode_badge(&painter, rect);
        if !playing {
            self.drop_asset_ui(ui, &response, rect);
        }
        if self.viewport.is_3d {
            self.viewport_3d_ui(ui, &response, rect);
            return;
        }
        // Phase 42 : cadrage demandé par l'IA (`focus_view`).
        if let Some(target) = self.state.focus_request.take() {
            match target.and_then(|id| self.viewport.last_sprites.iter().find(|(i, _)| *i == id)) {
                Some((_, sprite)) => {
                    let height = (sprite.size.abs().max_element() * 4.0).max(4.0);
                    self.viewport.camera = se_render::Camera2d::new(sprite.position, height);
                }
                None => self.ui_state.want_frame_all = true,
            }
        }
        if std::mem::take(&mut self.ui_state.want_frame_selection) {
            self.state.focus_request = Some(self.state.selected);
        }
        if self.ui_state.want_frame_all && self.viewport.has_content_2d() {
            self.viewport
                .frame_all(rect.width() / rect.height().max(1.0));
            self.ui_state.want_frame_all = false;
            self.ui_state.want_scene_view = false;
        }

        // Zoom (molette) autour du curseur, déplacement (clic droit / milieu).
        // La molette va au jeu en lecture, s'il s'en sert (phase 131).
        let wheel_to_game = playing && self.state.game_io.uses_wheel();
        if response.hovered() && !wheel_to_game {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                let factor = (-scroll * 0.002).exp();
                if let Some(pos) = response.hover_pos() {
                    let before = self.viewport.screen_to_world(rect, pos);
                    self.viewport.camera.view_height =
                        (self.viewport.camera.view_height * factor).clamp(0.5, 2000.0);
                    let after = self.viewport.screen_to_world(rect, pos);
                    self.viewport.camera.position += before - after;
                }
            }
        }
        let pan = ui.input(|i| {
            i.pointer.button_down(egui::PointerButton::Secondary)
                || i.pointer.button_down(egui::PointerButton::Middle)
        });
        if pan && (response.hovered() || self.ui_state.panning) {
            self.ui_state.panning = true;
            let delta = ui.input(|i| i.pointer.delta());
            let scale = self.viewport.camera.view_height / rect.height().max(1.0);
            self.viewport.camera.position += glam::Vec2::new(-delta.x * scale, delta.y * scale);
        } else {
            self.ui_state.panning = false;
        }

        // Phase 135 : pendant le jeu, un clic va aux scripts (`on_click`).
        if playing && let Some(pos) = response.interact_pointer_pos() {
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
        if !playing {
            self.edit_2d(ui, &response, rect);
            self.draw_selection_2d(&painter, rect);
        }

        painter.text(
            rect.right_bottom() + egui::vec2(-10.0, -8.0),
            egui::Align2::RIGHT_BOTTOM,
            format!(
                "{:.1} m · ({:.1}, {:.1})",
                self.viewport.camera.view_height,
                self.viewport.camera.position.x,
                self.viewport.camera.position.y
            ),
            egui::FontId::monospace(11.0),
            color::MUTED,
        );
    }

    /// Mode et outil courants, en haut à gauche de la vue.
    /// Mode et outil, en haut à droite : le haut à gauche est la place habituelle du score.
    fn mode_badge(&self, painter: &egui::Painter, rect: egui::Rect) {
        let label = match self.state.mode() {
            PlayMode::Edit => "Édition",
            PlayMode::Playing => "Lecture",
            PlayMode::Paused => "Pause",
        };
        let text_color = if self.state.mode() == PlayMode::Playing {
            color::ACCENT
        } else {
            color::MUTED
        };
        painter.text(
            rect.right_top() + egui::vec2(-10.0, 24.0),
            egui::Align2::RIGHT_TOP,
            format!(
                "Outil : {} ({})",
                self.ui_state.tool.label(),
                self.ui_state.tool.key()
            ),
            egui::FontId::proportional(11.0),
            color::MUTED,
        );
        painter.text(
            rect.right_top() + egui::vec2(-10.0, 8.0),
            egui::Align2::RIGHT_TOP,
            label,
            egui::FontId::proportional(12.0),
            text_color,
        );
    }

    fn hierarchy_ui(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let empty = self.state.entity_count() == 0;
            let is_3d = self.viewport.is_3d;
            let at = if is_3d {
                // Posé sur le sol de la vue (un cube fait 1 m de haut).
                let target = self.viewport.orbit.unwrap_or_default().target;
                glam::DVec3::new(target.x, target.y.max(0.5), target.z)
            } else {
                self.viewport.camera.position.extend(0.0).as_dvec3()
            };
            let mut create = None;
            let add = ui
                .button("+ Entité")
                .on_hover_text("Ajoute un carré (2D) ou un cube (3D) au centre de la vue");
            tutorial::spotlight(ui.ctx(), self.state, Target::AddEntity, &add);
            if add.clicked() {
                create = Some(if is_3d {
                    ObjectKind::Cube
                } else {
                    ObjectKind::Square
                });
            }
            let other = ui.menu_button("Autre", |ui| {
                // Une scène est 2D ou 3D : seuls ses objets sont proposés, les deux si elle
                // est vide.
                if (empty || !is_3d) && ui.button("Carré 2D").clicked() {
                    create = Some(ObjectKind::Square);
                }
                if (empty || is_3d) && ui.button("Cube 3D").clicked() {
                    create = Some(ObjectKind::Cube);
                }
                if ui.button("Texte à l'écran").clicked() {
                    create = Some(ObjectKind::Text);
                }
                if is_3d && ui.button("Lumière").clicked() {
                    create = Some(ObjectKind::Light);
                }
                let liquid = (empty || is_3d) && self.liquid_create_ui(ui);
                let broken = (empty || is_3d) && self.destruction_create_ui(ui);
                let bearing = (empty || is_3d) && self.structure_create_ui(ui);
                let wind = (empty || is_3d) && self.wind_create_ui(ui);
                let electric = (empty || is_3d) && self.electric_create_ui(ui);
                let gas = (empty || is_3d) && self.gas_create_ui(ui);
                if liquid || broken || bearing || wind || electric || gas || create.is_some() {
                    ui.close();
                }
            });
            tutorial::spotlight(ui.ctx(), self.state, Target::Other, &other.response);
            if let Some(kind) = create {
                self.state.create_object(kind, at);
            }
            if ui
                .add_enabled(
                    self.state.selected.is_some(),
                    egui::Button::new("Supprimer"),
                )
                .clicked()
            {
                self.state.delete_selected();
            }
        });
        ui.add(
            egui::TextEdit::singleline(&mut self.ui_state.hierarchy_filter)
                .hint_text("Filtrer…")
                .desired_width(f32::INFINITY),
        );
        ui.add_space(4.0);
        let filter = self.ui_state.hierarchy_filter.clone();
        // Phase 146 : seules les lignes visibles sont dessinées, quelle que soit la scène.
        let count = self.state.hierarchy_len(&filter);
        let height = (ui.text_style_height(&egui::TextStyle::Button)
            + 2.0 * ui.spacing().button_padding.y)
            .max(22.0);
        let mut area = egui::ScrollArea::vertical().auto_shrink(false);
        if self.ui_state.hierarchy_selected != self.state.selected {
            // Sélection faite ailleurs (viewport, IA…) : sa ligne vient à l'écran.
            self.ui_state.hierarchy_selected = self.state.selected;
            let entity = self.state.selected.and_then(|id| self.state.entity(id));
            self.state.reveal(entity);
            let count = self.state.hierarchy_len(&filter);
            let rows = self.state.hierarchy_rows(&filter, 0..count);
            if let Some(row) = rows
                .iter()
                .position(|row| Some(row.id) == self.state.selected)
                && !self.ui_state.hierarchy_shown.contains(&row)
            {
                let line = height + ui.spacing().item_spacing.y;
                let middle = ui.available_height() * 0.5;
                area = area.vertical_scroll_offset((row as f32 * line - middle).max(0.0));
            }
        }
        let mut attach: Option<(EntityId, Option<EntityId>)> = None;
        // Maj + clic : tout ce qui est entre l'objet principal et celui-ci.
        let mut range_to: Option<(EntityId, EntityId)> = None;
        area.show_rows(ui, height, count, |ui, range| {
            self.ui_state.hierarchy_shown = range.clone();
            let last = range.end == count;
            for row in self.state.hierarchy_rows(&filter, range) {
                let crate::outline::Row { id, depth, .. } = row;
                let name = entity_name(self.state, id);
                let selected = self.state.is_selected(id);
                let label = if name.is_empty() {
                    "(sans nom)"
                } else {
                    name.as_str()
                };
                // Présence (phase 58) : qui d'autre a sélectionné cette entité.
                let watchers = self.state.collab_watchers(id);
                let right = if watchers.is_empty() {
                    RichText::new(format!("#{id}"))
                        .monospace()
                        .color(color::MUTED)
                        .small()
                } else {
                    RichText::new(format!("{} · #{id}", watchers.join(", ")))
                        .color(color::ACCENT)
                        .small()
                };
                let r = ui
                    .horizontal(|ui| {
                        ui.add_space(depth as f32 * 14.0);
                        if row.parent && filter.is_empty() {
                            let folded = self.state.outline().is_folded(id);
                            let size = egui::vec2(14.0, height);
                            let (area, arrow) = ui.allocate_exact_size(size, Sense::click());
                            draw_fold_arrow(ui, area, folded, arrow.hovered());
                            arrow.widget_info(|| {
                                let verb = if folded { "Déplier" } else { "Replier" };
                                let label = format!("{verb} {label}");
                                egui::WidgetInfo::labeled(egui::Role::Button, true, label)
                            });
                            if arrow.clicked() {
                                self.state.outline().fold(id, !folded);
                            }
                        }
                        ui.add(
                            egui::Button::selectable(selected, RichText::new(label))
                                .right_text(right)
                                .sense(egui::Sense::click_and_drag())
                                .min_size(egui::vec2(ui.available_width(), height)),
                        )
                    })
                    .inner;
                if r.clicked() {
                    let (ctrl, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
                    let from = self.state.selected.filter(|_| shift);
                    if let Some(from) = from {
                        range_to = Some((from, id));
                    } else if ctrl {
                        self.state.toggle_selected(id);
                    } else {
                        self.state.select([id]);
                    }
                    self.ui_state.hierarchy_selected = self.state.selected;
                }
                r.dnd_set_drag_payload(id);
                if r.dnd_hover_payload::<EntityId>()
                    .is_some_and(|dragged| *dragged != id)
                {
                    ui.painter().rect_stroke(
                        r.rect,
                        4.0,
                        egui::Stroke::new(1.5, color::ACCENT),
                        egui::StrokeKind::Inside,
                    );
                }
                if let Some(dragged) = r.dnd_release_payload::<EntityId>()
                    && *dragged != id
                {
                    attach = Some((*dragged, Some(id)));
                }
                if let Some(asset) = r.dnd_release_payload::<assets::AssetDrag>()
                    && AssetKind::of(&asset.0) == Some(AssetKind::Script)
                {
                    self.state.put_script(id, &asset.0);
                }
                let mut action = None;
                r.context_menu(|ui| {
                    if ui.button("Dupliquer").clicked() {
                        action = Some(PaletteAction::Duplicate);
                    }
                    if ui.button("Grouper").clicked() {
                        action = Some(PaletteAction::Group);
                    }
                    if row.parent && ui.button("Dégrouper").clicked() {
                        action = Some(PaletteAction::Ungroup);
                    }
                    if ui.button("Poser dessous").clicked() {
                        action = Some(PaletteAction::DropDown);
                    }
                    if depth > 0 && ui.button("Détacher").clicked() {
                        attach = Some((id, None));
                        ui.close();
                    }
                    if action.is_some() {
                        ui.close();
                    }
                });
                if let Some(action) = action {
                    if !self.state.is_selected(id) {
                        self.state.select([id]);
                    }
                    self.ui_state.run(action, self.state);
                }
                r.on_hover_text(
                    "Glisser sur une autre entité pour l'y attacher ; dans le vide sous la \
                         liste (ou clic droit) pour la détacher",
                );
            }
            if !last {
                return;
            }
            // Le vide sous la liste : lâcher ici détache.
            let rest = ui.available_size().max(egui::vec2(0.0, 24.0));
            let (_, empty) = ui.allocate_exact_size(rest, egui::Sense::hover());
            if let Some(dragged) = empty.dnd_release_payload::<EntityId>() {
                attach = Some((*dragged, None));
            }
        });
        if let Some((child, parent)) = attach {
            self.state.attach_with_selection(child, parent);
        }
        if let Some((from, to)) = range_to {
            let count = self.state.hierarchy_len(&filter);
            let rows = self.state.hierarchy_rows(&filter, 0..count);
            let place = |id| rows.iter().position(|row| row.id == id);
            if let (Some(a), Some(b)) = (place(from), place(to)) {
                let between = rows[a.min(b)..=a.max(b)].iter().map(|row| row.id);
                self.state.select(std::iter::once(from).chain(between));
            }
        }
    }

    fn inspector_ui(&mut self, ui: &mut Ui) {
        let Some(id) = self.state.selected else {
            ui.label(RichText::new("Aucune entité sélectionnée").color(color::MUTED));
            return;
        };
        let Some(entity) = self.state.entity(id) else {
            self.state.selected = None;
            return;
        };
        let components = self
            .state
            .engine
            .registry
            .serialize_entity(&self.state.engine.world, entity)
            .unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Entité #{id}")).heading());
        });
        let several = self.state.selection_len();
        if several > 1 {
            ui.label(
                RichText::new(format!(
                    "{several} objets sélectionnés : chaque réglage s'applique à tous"
                ))
                .color(color::ACCENT),
            );
            ui.horizontal_wrapped(|ui| {
                let mut action = None;
                if ui.button("Grouper").clicked() {
                    action = Some(PaletteAction::Group);
                }
                if ui.button("Dupliquer").clicked() {
                    action = Some(PaletteAction::Duplicate);
                }
                if ui.button("Poser dessous").clicked() {
                    action = Some(PaletteAction::DropDown);
                }
                if let Some(action) = action {
                    self.ui_state.run(action, self.state);
                }
            });
        }
        ui.add_space(4.0);

        // Nom.
        if let Some(Value::String(name)) = components.get("Name") {
            let key = (id.0, "Name".to_owned());
            let buffer = self
                .ui_state
                .json_buffers
                .entry(key.clone())
                .or_insert_with(|| name.clone());
            let r = ui.add(egui::TextEdit::singleline(buffer).desired_width(f32::INFINITY));
            if r.lost_focus() && *buffer != *name {
                let value = json!(buffer.clone());
                self.ui_state.json_buffers.remove(&key);
                self.state.execute(Command::SetComponent {
                    id,
                    name: "Name".into(),
                    value,
                });
            } else if !r.has_focus() {
                *buffer = name.clone();
            }
        }

        ui.add_space(6.0);
        self.matter_ui(ui, id, entity);
        self.liquid_ui(ui, id, entity);
        self.sky_ui(ui, id, entity);
        self.gas_ui(ui, id, entity);
        self.heat_ui(ui, id, entity);
        self.electric_ui(ui, id, entity);
        self.destruction_ui(ui, id, entity);
        self.structure_ui(ui, id, entity);
        self.wind_ui(ui, id, entity);

        let mut remove = None;
        for (name, value) in inspector_order(&components) {
            ui.add_space(6.0);
            egui::Frame::new()
                .fill(color::PANEL_HEADER)
                .corner_radius(CornerRadius::same(theme::CONTROL_RADIUS))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        theme::section(ui, name);
                        if let Some(article) = crate::guides::help::for_component(name) {
                            self.ui_state.help_bubble(ui, article);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .small_button("×")
                                .on_hover_text("Retirer le composant")
                                .clicked()
                            {
                                remove = Some(name.clone());
                            }
                        });
                    });
                    if name == "Transform" {
                        self.transform_fields(ui, id, entity);
                    } else if name == "Transform3d" {
                        self.transform3d_fields(ui, id, entity);
                    } else if name == "Data" {
                        self.data_fields(ui, id, entity);
                        egui::CollapsingHeader::new("Texte JSON")
                            .id_salt(("data-json", id.0))
                            .show(ui, |ui| self.json_editor(ui, id, name, value));
                    } else {
                        self.color_field(ui, id, entity, name);
                        self.json_editor(ui, id, name, value);
                    }
                });
        }
        if let Some(name) = remove {
            self.state.component_on_selection(&name, None);
        }

        ui.add_space(8.0);
        let missing: Vec<&str> = self
            .state
            .engine
            .registry
            .names()
            .into_iter()
            .filter(|n| !components.contains_key(*n) && !se_mcp::ENGINE_COMPONENTS.contains(n))
            .collect();
        if !missing.is_empty() {
            if !components.contains_key("Script") {
                let button = theme::accent_button(ui, "Ajouter un script")
                    .on_hover_text("Crée un script de départ et l'ouvre dans l'onglet Code");
                tutorial::spotlight(ui.ctx(), self.state, Target::AddScript, &button);
                if button.clicked()
                    && let Some(file) = self.state.add_script(id)
                {
                    self.code_show(&file);
                }
                ui.add_space(4.0);
            }
            let menu = ui.menu_button("+ Ajouter un composant", |ui| {
                let filter = &mut self.ui_state.component_filter;
                let field =
                    ui.add(egui::TextEdit::singleline(filter).hint_text("Chercher un composant…"));
                // Ouvert : on peut taper tout de suite.
                if ui.memory(|m| m.focused().is_none()) {
                    field.request_focus();
                }
                let found: Vec<&str> = missing
                    .into_iter()
                    .filter(|name| matches(name, filter))
                    .collect();
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let mut chosen = found.first().copied().filter(|_| enter);
                egui::ScrollArea::vertical()
                    .max_height(420.0)
                    .show(ui, |ui| {
                        for name in found {
                            if ui.button(name).clicked() {
                                chosen = Some(name);
                            }
                        }
                    });
                if let Some(name) = chosen {
                    if name == "Script" {
                        // Un script a besoin de son fichier : même action que le bouton.
                        if let Some(file) = self.state.add_script(id) {
                            self.code_show(&file);
                        }
                    } else {
                        let value = se_mcp::starting_value(name);
                        self.state.component_on_selection(name, Some(&value));
                    }
                    ui.close();
                }
            });
            if menu.inner.is_none() {
                self.ui_state.component_filter.clear();
            }
        }
    }

    fn transform_fields(&mut self, ui: &mut Ui, id: EntityId, entity: bevy_ecs::entity::Entity) {
        let Some(mut t) = self
            .state
            .engine
            .world
            .get::<se_ecs::Transform>(entity)
            .copied()
        else {
            return;
        };
        let before = t;
        let mut responses = Vec::new();
        egui::Grid::new(("transform", id.0))
            .num_columns(3)
            .spacing([6.0, 4.0])
            .show(ui, |ui| {
                ui.spacing_mut().button_padding.x = 5.0;
                ui.label("Position");
                responses.push(
                    ui.add(
                        egui::DragValue::new(&mut t.translation.x)
                            .speed(0.05)
                            .max_decimals(2)
                            .prefix("x "),
                    ),
                );
                responses.push(
                    ui.add(
                        egui::DragValue::new(&mut t.translation.y)
                            .speed(0.05)
                            .max_decimals(2)
                            .prefix("y "),
                    ),
                );
                ui.end_row();
                ui.label("Rotation");
                let mut deg = t.rotation.to_degrees();
                let r = ui.add(egui::DragValue::new(&mut deg).speed(1.0).suffix("°"));
                if r.changed() {
                    t.rotation = deg.to_radians();
                }
                responses.push(r);
                ui.end_row();
                ui.label("Échelle");
                responses.push(
                    ui.add(
                        egui::DragValue::new(&mut t.scale.x)
                            .speed(0.02)
                            .max_decimals(2)
                            .prefix("x "),
                    ),
                );
                responses.push(
                    ui.add(
                        egui::DragValue::new(&mut t.scale.y)
                            .speed(0.02)
                            .max_decimals(2)
                            .prefix("y "),
                    ),
                );
                ui.end_row();
            });
        self.live_edit(id, entity, "Transform", before, t, &responses);
    }

    fn transform3d_fields(&mut self, ui: &mut Ui, id: EntityId, entity: bevy_ecs::entity::Entity) {
        let Some(mut t) = self
            .state
            .engine
            .world
            .get::<se_ecs::Transform3d>(entity)
            .copied()
        else {
            return;
        };
        let before = t;
        let mut responses = Vec::new();
        egui::Grid::new(("transform3d", id.0))
            .num_columns(4)
            .spacing([4.0, 4.0])
            .show(ui, |ui| {
                ui.spacing_mut().button_padding.x = 5.0;
                ui.label("Position");
                let mut position = t.position();
                for (axis, v) in ["x ", "y ", "z "].into_iter().zip(position.as_mut()) {
                    let field = egui::DragValue::new(v).speed(0.05).max_decimals(2);
                    responses.push(ui.add(field.prefix(axis)));
                }
                if position != t.position() {
                    t.set_position(position);
                }
                ui.end_row();
                for (label, value, speed, suffix) in [
                    ("Rotation", &mut t.rotation, 1.0, "°"),
                    ("Échelle", &mut t.scale, 0.02, ""),
                ] {
                    ui.label(label);
                    for (axis, v) in ["x ", "y ", "z "].into_iter().zip(value.as_mut()) {
                        responses.push(
                            ui.add(
                                egui::DragValue::new(v)
                                    .speed(speed)
                                    .max_decimals(2)
                                    .prefix(axis)
                                    .suffix(suffix),
                            ),
                        );
                    }
                    ui.end_row();
                }
            });
        self.live_edit(id, entity, "Transform3d", before, t, &responses);
    }

    /// Réglages du jeu (`Data`) : un champ par nombre et par valeur vrai / faux.
    fn data_fields(&mut self, ui: &mut Ui, id: EntityId, entity: bevy_ecs::entity::Entity) {
        let Some(before) = self
            .state
            .engine
            .world
            .get::<se_script::Data>(entity)
            .cloned()
        else {
            return;
        };
        let mut after = before.clone();
        let mut responses = Vec::new();
        egui::Grid::new(("data", id.0))
            .num_columns(2)
            .spacing([10.0, 4.0])
            .show(ui, |ui| {
                for (key, value) in &mut after.0 {
                    if let Value::Bool(on) = value {
                        ui.label(key);
                        responses.push(ui.checkbox(on, if *on { "oui" } else { "non" }));
                        ui.end_row();
                    } else if let Some(mut number) = value.as_f64() {
                        ui.label(key);
                        let r =
                            ui.add(egui::DragValue::new(&mut number).speed(0.1).max_decimals(3));
                        if r.changed() {
                            // Un nombre rond reste écrit sans décimale dans la scène.
                            *value = if number.fract() == 0.0 && number.abs() < 1e15 {
                                json!(number as i64)
                            } else {
                                json!(number)
                            };
                        }
                        responses.push(r);
                        ui.end_row();
                    }
                }
            });
        self.live_edit(id, entity, "Data", before, after, &responses);
    }

    /// Bouton de couleur des composants visibles (`Sprite`, `Model3d`).
    fn color_field(
        &mut self,
        ui: &mut Ui,
        id: EntityId,
        entity: bevy_ecs::entity::Entity,
        component: &str,
    ) {
        let world = &self.state.engine.world;
        match component {
            "Sprite" => {
                if let Some(before) = world.get::<se_ecs::Sprite>(entity).cloned() {
                    let mut after = before.clone();
                    let r = color_button(ui, &mut after.color);
                    tutorial::spotlight(ui.ctx(), self.state, Target::Color, &r);
                    self.live_edit(id, entity, "Sprite", before, after, &[r]);
                }
            }
            "Model3d" => {
                if let Some(before) = world.get::<se_ecs::Model3d>(entity).cloned() {
                    let mut after = before.clone();
                    let r = color_button(ui, &mut after.tint);
                    self.live_edit(id, entity, "Model3d", before, after, &[r]);
                }
            }
            _ => {}
        }
    }

    /// Réglage d'un composant par des champs : aperçu en direct, puis une seule commande
    /// annulable quand la souris ou le clavier quitte les champs.
    fn live_edit<T>(
        &mut self,
        id: EntityId,
        entity: bevy_ecs::entity::Entity,
        component: &'static str,
        before: T,
        after: T,
        responses: &[egui::Response],
    ) where
        T: bevy_ecs::component::Component<Mutability = bevy_ecs::component::Mutable>
            + serde::Serialize
            + PartialEq,
    {
        let changed = after != before;
        let started = responses
            .iter()
            .any(|r| r.drag_started() || r.gained_focus());
        let ended = responses.iter().any(|r| r.drag_stopped() || r.lost_focus());
        let key = Some((id, component));
        let drag = &mut self.ui_state.transform_drag;
        if (started || changed)
            && drag.id != key
            && let Ok(original) = serde_json::to_value(&before)
        {
            drag.id = key;
            drag.original = Some(original);
        }
        if changed && let Some(mut live) = self.state.engine.world.get_mut::<T>(entity) {
            // Aperçu en direct ; la commande annulable est créée au relâchement.
            *live = after;
            se_ecs::refresh_children(&mut self.state.engine.world, entity);
        }
        let dragging = responses.iter().any(egui::Response::dragged);
        let focused = responses.iter().any(egui::Response::has_focus);
        // Les couleurs se règlent dans une fenêtre à part : on attend que la souris soit relâchée.
        let held = responses
            .iter()
            .any(|r| r.ctx.input(|i| i.pointer.any_down()));
        if (ended || (!dragging && !focused && !held))
            && drag.id == key
            && let Some(original) = drag.original.take()
        {
            drag.id = None;
            commit_component(self.state, id, component, original);
        }
    }

    fn json_editor(&mut self, ui: &mut Ui, id: EntityId, name: &str, value: &Value) {
        let key = (id.0, name.to_owned());
        let pretty = serde_json::to_string_pretty(value).unwrap_or_default();
        let base = self
            .ui_state
            .json_bases
            .entry(key.clone())
            .or_insert_with(|| pretty.clone());
        let buffer = self
            .ui_state
            .json_buffers
            .entry(key.clone())
            .or_insert_with(|| pretty.clone());
        let r = ui.add(
            egui::TextEdit::multiline(buffer)
                .code_editor()
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        );
        let parsed: Result<Value, _> = serde_json::from_str(buffer);
        let changed = *buffer != *base;
        let old = if changed { base.clone() } else { String::new() };
        if !r.has_focus() && !changed && *buffer != pretty {
            buffer.clone_from(&pretty);
            *base = pretty;
        }
        if changed {
            ui.horizontal(|ui| match &parsed {
                Ok(v) => {
                    if theme::accent_button(ui, "Appliquer").clicked() {
                        let value = v.clone();
                        self.ui_state.json_buffers.remove(&key);
                        self.ui_state.json_bases.remove(&key);
                        let before = serde_json::from_str(&old).unwrap_or_default();
                        let mut commands = self.state.spread_edit(id, name, &before, &value);
                        commands.insert(
                            0,
                            Command::SetComponent {
                                id,
                                name: name.to_owned(),
                                value,
                            },
                        );
                        self.state.execute_all("régler", commands);
                    }
                    if ui.button("Annuler").clicked() {
                        self.ui_state.json_buffers.remove(&key);
                        self.ui_state.json_bases.remove(&key);
                    }
                }
                Err(e) => {
                    ui.label(
                        RichText::new(format!("JSON invalide : {e}"))
                            .color(color::ERROR)
                            .small(),
                    );
                }
            });
        }
    }

    fn console_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui.small_button("Effacer").clicked() {
                self.state.console.clear();
            }
            ui.label(
                RichText::new(format!("{} messages", self.state.console.len()))
                    .color(color::MUTED)
                    .small(),
            );
        });
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for line in &self.state.console {
                    let c = match line.severity {
                        Severity::Info => color::TEXT,
                        Severity::Warn => color::WARN,
                        Severity::Error => color::ERROR,
                    };
                    ui.label(RichText::new(&line.text).monospace().color(c));
                }
            });
    }

    fn journal_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(
                &mut self.ui_state.journal_view_commands,
                false,
                "Appels MCP",
            );
            ui.selectable_value(&mut self.ui_state.journal_view_commands, true, "Commandes");
        });
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                if self.ui_state.journal_view_commands {
                    for e in self.state.history.journal.entries() {
                        let (text, c) = match &e.result {
                            Ok(s) => (s.clone(), color::TEXT),
                            Err(s) => (s.clone(), color::ERROR),
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!("#{}", e.seq))
                                    .monospace()
                                    .color(color::MUTED),
                            );
                            ui.label(RichText::new(e.source.to_string()).color(color::ACCENT));
                            ui.label(
                                RichText::new(format!("{:?}", e.action).to_lowercase())
                                    .color(color::MUTED),
                            );
                            ui.label(RichText::new(text).color(c));
                        });
                    }
                } else {
                    if self.state.mcp_log.is_empty() {
                        ui.label(
                            RichText::new("Aucun appel MCP pour l'instant.").color(color::MUTED),
                        );
                    }
                    for e in self.state.mcp_log.entries() {
                        let (text, c) = match &e.result {
                            Ok(s) => (s.clone(), color::OK),
                            Err(s) => (s.clone(), color::ERROR),
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!("#{}", e.seq))
                                    .monospace()
                                    .color(color::MUTED),
                            );
                            ui.label(RichText::new(&e.client).color(color::ACCENT));
                            ui.label(RichText::new(&e.tool).monospace().strong());
                            let mut params = e.params.to_string();
                            if params.len() > 120 {
                                params =
                                    format!("{}…", params.chars().take(120).collect::<String>());
                            }
                            ui.label(
                                RichText::new(params)
                                    .monospace()
                                    .color(color::MUTED)
                                    .small(),
                            );
                            ui.label(RichText::new(format!("→ {text}")).color(c));
                        });
                    }
                }
            });
    }
}

/// Poignées de l'outil courant autour de la sélection (X rouge, Y vert, comme les éditeurs 3D).
/// Colonne de la fenêtre des raccourcis.
fn shortcut_list(ui: &mut Ui, id: &str, shortcuts: &[(&str, &str, &str)]) {
    let mut group = "";
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([24.0, 6.0])
        .show(ui, |ui| {
            for (keys, label, of) in shortcuts {
                if *of != group {
                    group = of;
                    ui.label(RichText::new(of.to_uppercase()).color(color::MUTED).small());
                    ui.end_row();
                }
                ui.label(RichText::new(*keys).monospace().color(color::ACCENT));
                ui.label(*label);
                ui.end_row();
            }
        });
}

/// Triangle d'une branche de l'arbre : vers la droite repliée, vers le bas dépliée.
fn draw_fold_arrow(ui: &Ui, area: egui::Rect, folded: bool, hovered: bool) {
    let center = area.center();
    let points = if folded {
        [(-2.5, -4.0), (3.0, 0.0), (-2.5, 4.0)]
    } else {
        [(-4.0, -2.5), (4.0, -2.5), (0.0, 3.0)]
    };
    let fill = if hovered { color::TEXT } else { color::MUTED };
    ui.painter().add(egui::Shape::convex_polygon(
        points
            .iter()
            .map(|(x, y)| center + egui::vec2(*x, *y))
            .collect(),
        fill,
        Stroke::NONE,
    ));
}

fn draw_gizmo(painter: &egui::Painter, tool: GizmoTool, center: egui::Pos2, rotation: f32) {
    let red = Color32::from_rgb(0xff, 0x7b, 0x72);
    let green = Color32::from_rgb(0x7b, 0xd8, 0x8f);
    let len = 56.0;
    let (sin, cos) = rotation.sin_cos();
    // Axes locaux (Y écran vers le bas).
    let x_axis = egui::vec2(cos, -sin);
    let y_axis = egui::vec2(-sin, -cos);
    match tool {
        GizmoTool::Select => {}
        GizmoTool::Move => {
            for (axis, c) in [(egui::vec2(1.0, 0.0), red), (egui::vec2(0.0, -1.0), green)] {
                let tip = center + axis * len;
                painter.line_segment([center, tip], Stroke::new(2.5, c));
                let side = egui::vec2(-axis.y, axis.x) * 6.0;
                painter.add(egui::Shape::convex_polygon(
                    vec![tip + axis * 12.0, tip + side, tip - side],
                    c,
                    Stroke::NONE,
                ));
            }
            painter.rect_filled(
                egui::Rect::from_min_size(center + egui::vec2(8.0, -20.0), egui::vec2(12.0, 12.0)),
                CornerRadius::same(2),
                color::ACCENT.gamma_multiply(0.6),
            );
        }
        GizmoTool::Rotate => {
            painter.circle_stroke(center, len, Stroke::new(2.0, color::ACCENT));
            painter.line_segment([center, center + x_axis * len], Stroke::new(1.5, red));
            painter.circle_filled(center + x_axis * len, 5.0, color::ACCENT);
        }
        GizmoTool::Scale => {
            for (axis, c) in [(x_axis, red), (y_axis, green)] {
                let tip = center + axis * len;
                painter.line_segment([center, tip], Stroke::new(2.5, c));
                painter.rect_filled(
                    egui::Rect::from_center_size(tip, egui::vec2(10.0, 10.0)),
                    CornerRadius::same(2),
                    c,
                );
            }
            painter.rect_filled(
                egui::Rect::from_center_size(center, egui::vec2(10.0, 10.0)),
                CornerRadius::same(2),
                color::ACCENT,
            );
        }
    }
}

/// Remplace la prévisualisation par une vraie commande annulable.
fn commit_component(state: &mut EditorState, id: EntityId, component: &str, original: Value) {
    let Some(e) = state.entity(id) else { return };
    let Ok(Some(current)) = state.engine.registry.get(&state.engine.world, e, component) else {
        return;
    };
    if current == original {
        return;
    }
    // Remet l'original pour que l'inverse de la commande le restaure.
    let mut commands = state.spread_edit(id, component, &original, &current);
    let mut entity = state.engine.world.entity_mut(e);
    let _ = state
        .engine
        .registry
        .insert(&mut entity, component, original);
    se_ecs::refresh_children(&mut state.engine.world, e);
    commands.insert(
        0,
        Command::SetComponent {
            id,
            name: component.to_owned(),
            value: current,
        },
    );
    state.execute_all("régler", commands);
}

pub(crate) fn list_files(root: &std::path::Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path
                .extension()
                .is_none_or(|e| e != se_core::META_EXTENSION)
            {
                out.push(path);
            }
            if out.len() > 2000 {
                break;
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// Tout composant proposé par « + Ajouter un composant » s'ajoute vraiment.
    #[test]
    fn every_offered_component_has_a_valid_default() {
        let dir = std::env::temp_dir().join("se_panels_defaults");
        let state = EditorState::new(&dir, dir.join("mcp.json")).unwrap();
        let registry = &state.engine.registry;
        let refused: Vec<String> = registry
            .names()
            .into_iter()
            .filter(|name| !se_mcp::ENGINE_COMPONENTS.contains(name))
            .filter_map(|name| {
                let raw = se_mcp::starting_value(name).to_string();
                registry.decode(name, &raw).err().map(|e| e.to_string())
            })
            .collect();
        assert!(
            refused.is_empty(),
            "nouveau composant : donner sa valeur de départ dans `se_mcp::starting_value`, ou l'ajouter \
             à `ENGINE_COMPONENTS` si le moteur le pose seul\n{}",
            refused.join("\n")
        );
    }

    fn shot(state: &mut EditorState) -> Value {
        let world = &mut state.engine.world;
        json!(se_command::world_snapshot(world, &state.engine.registry).unwrap())
    }

    /// Premier endroit où deux scènes diffèrent.
    fn gap(a: &Value, b: &Value, path: &str) -> Option<String> {
        if a == b {
            return None;
        }
        if let (Value::Object(x), Value::Object(y)) = (a, b) {
            let keys: std::collections::BTreeSet<_> = x.keys().chain(y.keys()).collect();
            return keys.into_iter().find_map(|k| match (x.get(k), y.get(k)) {
                (Some(p), Some(q)) => gap(p, q, &format!("{path}/{k}")),
                (Some(_), None) => Some(format!("{path}/{k} perdu")),
                _ => Some(format!("{path}/{k} apparu")),
            });
        }
        Some(format!("{path} : {a:.120} → {b:.120}"))
    }

    /// Chaque composant proposé vit toute sa vie dans l'éditeur sans rien changer en douce :
    /// ajouté, annulé, rétabli, joué puis arrêté, retiré, enregistré, rouvert, dupliqué,
    /// supprimé.
    #[test]
    fn every_component_survives_its_life_in_the_editor() {
        let dir = std::env::temp_dir().join(format!("se_panels_vie_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("cine")).unwrap();
        // La cinématique que `CinePlayback` nomme au départ.
        std::fs::write(
            dir.join("cine/intro.secine"),
            r#"{ "version": 1, "name": "intro", "duration": 1.0 }"#,
        )
        .unwrap();
        let mut state = EditorState::new(&dir, dir.join("mcp.json")).unwrap();
        let names: Vec<String> = state
            .engine
            .registry
            .names()
            .into_iter()
            .filter(|name| !se_mcp::ENGINE_COMPONENTS.contains(name))
            .map(str::to_owned)
            .collect();
        let only = std::env::var("SE_COMPOSANT").ok();
        let mut problems = Vec::new();
        for name in &names {
            if only.as_ref().is_some_and(|o| o != name) {
                continue;
            }
            let mut check = |step: &str, a: &Value, b: &Value| {
                if let Some(gap) = gap(a, b, "") {
                    problems.push(format!("{name}, {step} : {gap}"));
                }
            };
            state.new_scene();
            state.create_object(
                crate::state::ObjectKind::Cube,
                glam::DVec3::new(0.0, 1.0, 0.0),
            );
            if ["Name", "Transform3d", "Model3d"].contains(&name.as_str()) {
                state.component_on_selection(name, None);
            }
            let bare = shot(&mut state);
            if name == "Script" {
                let id = state.selected.unwrap();
                state.add_script(id).unwrap();
            } else {
                state.component_on_selection(name, Some(&se_mcp::starting_value(name)));
            }
            let with = shot(&mut state);
            state.undo();
            check("annuler l'ajout", &bare, &shot(&mut state));
            state.redo();
            check("rétablir l'ajout", &with, &shot(&mut state));
            state.save_scene();
            let path = state.scene_path.clone().unwrap();
            state.component_on_selection(name, None);
            check("retirer", &bare, &shot(&mut state));
            state.undo();
            check("annuler le retrait", &with, &shot(&mut state));
            state.play_seed = Some(1);
            let mut parts = Vec::new();
            for _ in 0..3 {
                state.play();
                state.step(20);
                parts.push(shot(&mut state));
                state.stop();
                check("jouer puis arrêter", &with, &shot(&mut state));
            }
            check("rejouer", &parts[1], &parts[2]);
            for _ in 0..3 {
                state.update(std::time::Duration::from_millis(50));
            }
            check("laisser ouvert après l'arrêt", &with, &shot(&mut state));
            state.open_scene(&path);
            // Les numéros changent à l'ouverture.
            let values = |v: &Value| json!(v.as_object().unwrap().values().collect::<Vec<_>>());
            check("rouvrir", &values(&with), &values(&shot(&mut state)));
            assert!(state.selected.is_none());
            let _ = std::fs::remove_file(&path);
        }
        let errors: Vec<String> = state
            .console
            .iter()
            .filter(|l| l.severity == Severity::Error)
            .map(|l| l.text.clone())
            .collect();
        let _ = std::fs::remove_dir_all(&dir);
        println!("{} composants", names.len());
        assert!(
            problems.is_empty() && errors.is_empty(),
            "\n{}\n-- console --\n{}",
            problems.join("\n"),
            errors.join("\n")
        );
    }
}
