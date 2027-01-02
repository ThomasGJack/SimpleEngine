//! Interface de l'éditeur : barre de menus, barre d'outils, panneaux ancrables, paramètres.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Color32, CornerRadius, Margin, RichText, Sense, Stroke, Ui};
use egui_dock::{DockArea, DockState, NodeIndex, TabViewer};
use se_command::{Command, EntityId, existing_ids};
use se_ecs::Name;
use se_mcp::{Permission, client_config_snippet, generate_token};
use serde_json::{Value, json};

use crate::fx::{self, Toast};
use crate::game_mouse::{FREE_KEY, GameMouse};
use crate::icons::{self, Icon};
use crate::moving::Change;
use crate::names;
use crate::palette::{
    CommandPalette, GizmoTool, PaletteAction, PaletteEntry, SHORTCUTS, SHOT, TABS,
};
use crate::placing::{AssetKind, matches};
use crate::play_place::PlayPlace;
use crate::prefs::Prefs;
use crate::state::{EditorState, ObjectKind, PlayMode, Severity};
use crate::team_bugs::Spot;
use crate::theme::{self, color};
use crate::thumbs::Thumbs;
use crate::tutorial::Target;
use crate::viewport::Viewport;

mod blackbox;
mod blind;
mod body;
mod brain;
mod cine;
mod clothes;
mod code;
mod collab;
mod crash;
mod creatures;
mod deploy;
mod destruction;
mod detail;
mod electric;
mod face;
mod fidelity;
mod gas;
mod heat;
mod heavens;
mod layers;
mod light_bake;
pub(crate) use light_bake::LightBakeJob;
mod light_meter;
mod liquid;
mod lives;
mod machines;
mod matter;
mod particles;
mod pixel;
mod players;
mod prefab;
mod profiler;
mod publish;
mod reports;
mod shots;
mod sky;
mod smoke_fire;
mod soil;
mod sort_view;
mod structure;
mod talk;
mod tester;
mod travel;
mod wind;
pub use blind::BlindPanel;
pub use brain::BrainPanel;
pub use cine::CinePanel;
pub use collab::CollabWindow;
pub use deploy::DeployWindow;
pub use fidelity::FidelityPanel;
pub use layers::LayersPanel;
pub use lives::LivesPanel;
pub use particles::ParticlesPanel;
pub use talk::TalkPanel;
pub use tester::TesterPanel;
mod real_trials;
mod reflection;
pub use code::{CodePanel, GitPanel, highlight};
pub use pixel::PixelPanel;
pub use players::PlayersWindow;
use playtest::Aim;
pub use publish::PublishWindow;
pub use reflection::{ReflectionPanel, load_flow};
mod ui_editor;
pub use ui_editor::UiEditorPanel;
mod pantin;
mod patine;
mod semis;
mod trees;
mod workshop;
pub use creatures::CreaturesPanel;
pub use pantin::PantinPanel;
pub use patine::PatinePanel;
pub use semis::SemisPanel;
pub use trees::TreesPanel;
pub use workshop::WorkshopPanel;
mod learn;
mod loading;
mod photo_object;
pub use loading::LoadingPanel;
pub use photo_object::PhotoObjectPanel;
mod mods;
pub use mods::ModsPanel;
mod ai_link;
mod assets;
mod bar;
mod compat;
mod engine_block;
mod fields;
mod folders;
mod horn;
mod mechanics;
mod photo;
mod scene2d;
pub use compat::CompatWindow;
mod playtest;
mod scene3d;
pub mod team;
pub mod team_bugs;
pub mod team_trials;
pub mod team_work;
mod tutorial;
mod unsaved;
mod welcome;
mod wheels;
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
    /// Phase 192 : le moteur comparé à ses références.
    Fidelity,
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
    /// Phase 178 : arbres d'une phrase.
    Trees,
    /// Phase 80 : animer un personnage (clips `.seclip`, Pantin).
    Pantin,
    /// Phase 86 : ce qui est moddable (Greffe).
    Mods,
    /// Phase 166 : créer un véhicule pièce par pièce.
    Workshop,
    /// Phase 177 : inventer une créature et la faire marcher.
    Creatures,
    /// Phase 180 : écran de chargement du jeu.
    Loading,
    /// Phase 216 : une photo devient un objet du jeu.
    PhotoObject,
    /// Phase 217 : l'IA joue au jeu et liste ses défauts.
    Tester,
    /// Le jeu en cours, hors de la scène : ouvert et fermé par l'éditeur, absent des menus.
    Game,
}

impl Tab {
    /// Tous les panneaux.
    pub const ALL: [Self; 24] = [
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
        Self::Profiler,
        Self::UiEditor,
        Self::Semis,
        Self::Patine,
        Self::Trees,
        Self::Workshop,
        Self::Creatures,
        Self::Fidelity,
        Self::Loading,
        Self::PhotoObject,
        Self::Tester,
    ];

    /// Panneau d'après son titre (sans tenir compte de la casse). Les titres d'avant la refonte
    /// marchent encore.
    #[must_use]
    pub fn from_title(title: &str) -> Option<Self> {
        match title.trim().to_lowercase().as_str() {
            "viewport" => return Some(Self::Viewport),
            "hiérarchie" => return Some(Self::Hierarchy),
            "console" => return Some(Self::Console),
            "assets" => return Some(Self::Assets),
            _ => {}
        }
        Self::ALL
            .into_iter()
            .find(|t| t.title().eq_ignore_ascii_case(title.trim()))
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Viewport => "Scène",
            Self::Hierarchy => "Objets",
            Self::Inspector => "Inspecteur",
            Self::Console => "Messages",
            Self::Journal => "Journal IA",
            Self::Assets => "Fichiers",
            Self::PixelArt => "Pixel art",
            Self::Profiler => "Profileur",
            Self::Fidelity => "Fidélité",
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
            Self::Trees => "Arbres",
            Self::Pantin => "Pantin",
            Self::Mods => "Mods",
            Self::Workshop => "Atelier",
            Self::Creatures => "Créatures",
            Self::Loading => "Chargement",
            Self::Game => "Jeu",
            Self::PhotoObject => "Photo en objet",
            Self::Tester => "Testeur",
        }
    }
}

/// Disposition complète : Objets à gauche, Inspecteur à droite, Scène au centre avec Fichiers,
/// Messages, Journal IA, Git, Profileur, Fidélité et Testeur en dessous, et tous les panneaux spécialisés.
#[must_use]
pub fn default_layout() -> DockState<Tab> {
    dock_of(
        vec![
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
            Tab::Trees,
            Tab::Pantin,
            Tab::Mods,
        ],
        vec![Tab::Inspector, Tab::Workshop, Tab::Creatures],
        vec![
            Tab::Assets,
            Tab::Console,
            Tab::Journal,
            Tab::Git,
            Tab::Profiler,
            Tab::Fidelity,
            Tab::Loading,
            Tab::PhotoObject,
            Tab::Tester,
        ],
    )
}

/// Disposition simple : la scène, les objets, leurs réglages, les fichiers, les messages et le
/// code. Les autres panneaux s'ouvrent par le menu Fenêtre ou la recherche.
#[must_use]
pub fn simple_layout() -> DockState<Tab> {
    dock_of(
        vec![Tab::Viewport, Tab::Code],
        vec![Tab::Inspector],
        vec![Tab::Assets, Tab::Console],
    )
}

fn layout(simple: bool) -> DockState<Tab> {
    if simple {
        simple_layout()
    } else {
        default_layout()
    }
}

fn dock_of(center: Vec<Tab>, right: Vec<Tab>, bottom: Vec<Tab>) -> DockState<Tab> {
    let mut dock = DockState::new(center);
    let surface = dock.main_surface_mut();
    let [middle, _left] = surface.split_left(NodeIndex::root(), 0.18, vec![Tab::Hierarchy]);
    let [middle, _right] = surface.split_right(middle, 0.745, right);
    surface.split_below(middle, 0.64, bottom);
    dock
}

/// Garde la largeur des colonnes Objets et Inspecteur quand la place du dock change (fenêtre
/// redimensionnée, aide ouverte), au lieu de les rétrécir jusqu'à couper leur contenu. Une
/// disposition refaite à la main n'est pas touchée.
fn keep_sides(dock: &mut DockState<Tab>, before: f32, width: f32) {
    const LEFT: f32 = 236.0;
    const RIGHT: f32 = 286.0;
    let tree = dock.main_surface_mut();
    let root = NodeIndex::root();
    let middle = root.right();
    let holds = |node: NodeIndex, tab: Tab| {
        tree.len() > node.0 && tree[node].tabs().is_some_and(|tabs| tabs.contains(&tab))
    };
    if width < 1.0 || !holds(root.left(), Tab::Hierarchy) || !holds(middle.right(), Tab::Inspector)
    {
        return;
    }
    let mut fraction = |node: NodeIndex, change: &dyn Fn(f32) -> f32| match &mut tree[node] {
        egui_dock::Node::Horizontal(split) => {
            split.fraction = change(split.fraction);
            split.fraction
        }
        _ => 0.0,
    };
    let left = fraction(root, &|f| f);
    let new = fraction(root, &|f| ((f * before).max(LEFT) / width).min(0.3));
    let old = before * (1.0 - left);
    let rest = width * (1.0 - new);
    fraction(middle, &|f| {
        (1.0 - (old * (1.0 - f)).max(RIGHT) / rest).max(0.5)
    });
}

/// Style des onglets aux couleurs Forge Doux.
fn dock_style(style: &egui::Style) -> egui_dock::Style {
    let mut s = egui_dock::Style::from_egui(style);
    s.dock_area_padding = Some(Margin::same(theme::PANEL_GAP as i8));
    s.main_surface_border_stroke = Stroke::NONE;
    s.separator.width = theme::PANEL_GAP;
    s.separator.color_idle = color::app_bg();
    s.separator.color_hovered = color::accent().gamma_multiply(0.5);
    s.separator.color_dragged = color::accent();
    s.tab_bar.bg_fill = color::panel();
    s.tab_bar.corner_radius = CornerRadius {
        nw: theme::PANEL_RADIUS,
        ne: theme::PANEL_RADIUS,
        sw: 0,
        se: 0,
    };
    s.tab_bar.height = 30.0;
    s.tab.tab_body.bg_fill = color::panel();
    s.tab.tab_body.stroke = Stroke::new(1.0, color::border());
    s.tab.tab_body.corner_radius = CornerRadius {
        nw: 0,
        ne: 0,
        sw: theme::PANEL_RADIUS,
        se: theme::PANEL_RADIUS,
    };
    s.tab.tab_body.inner_margin = Margin::same(8);
    s.tab.active.bg_fill = color::panel_header();
    s.tab.active.text_color = color::text();
    s.tab.focused.bg_fill = color::panel_header();
    s.tab.focused.text_color = color::accent();
    s.tab.inactive.bg_fill = color::panel();
    s.tab.inactive.text_color = color::muted();
    s.tab.hovered.text_color = color::text();
    s.tab.hline_below_active_tab_name = true;
    s
}

#[derive(Default)]
struct TransformDrag {
    /// Entité et composant (`Transform` ou `Transform3d`) en cours de réglage.
    id: Option<(EntityId, &'static str)>,
    original: Option<Value>,
    /// Champs touchés : pendant un essai, le jeu change aussi les autres.
    touched: BTreeSet<String>,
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
    /// Fenêtre « Paramètres d'affichage » ouverte.
    pub show_display: bool,
    /// Rapports de plantage et statistiques d'usage.
    pub reports: reports::ReportsWindow,
    /// Dernier panneau compté dans les statistiques.
    used_tab: Option<Tab>,
    /// Préférences d'affichage.
    pub prefs: Prefs,
    prefs_loaded: bool,
    /// Largeur du dock à la dernière image ; 0 : disposition neuve.
    dock_width: f32,
    toasts: Vec<Toast>,
    /// Messages de la console déjà vus ([`EditorState::said`]).
    seen_said: u64,
    thumbs: Thumbs,
    assets_shown: assets::Shown,
    /// Dossiers du panneau Fichiers.
    folders: folders::Folders,
    field_edit: Option<fields::Pending>,
    prefab_seen: Option<prefab::Seen>,
    learn: learn::LearnPanel,
    ai_link: ai_link::AiLinkWindow,
    hierarchy_filter: String,
    /// Luxmètre de la vue 3D.
    light_meter: light_meter::LightMeterTool,
    /// Ouvrir le menu « Qualité de l'image » de la barre d'outils.
    want_quality: bool,
    /// Recherche de la section « Matière réelle » de l'inspecteur.
    matter: matter::MatterPicker,
    /// Recherche de la section « Liquide réel ».
    liquid: liquid::LiquidPicker,
    /// Section « Ciel et météo ».
    sky: sky::SkySection,
    heavens: heavens::HeavensSection,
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
    travel: travel::Travel,
    assets_cache: Vec<PathBuf>,
    /// Révision de la liste des entités et nombre d'assets repris par la palette.
    palette_source: Option<(u64, usize)>,
    /// Lignes visibles de la Hiérarchie, et sélection déjà ramenée à l'écran.
    hierarchy_shown: std::ops::Range<usize>,
    hierarchy_selected: Option<EntityId>,
    assets_refreshed: Option<Instant>,
    /// Scène ouverte à cette lecture : une scène enregistrée sous un nouveau nom paraît aussitôt.
    assets_scene: Option<std::path::PathBuf>,
    copied: Option<(String, Instant)>,
    journal_view_commands: bool,
    /// Taille voulue du viewport en pixels physiques (pour le prochain rendu).
    pub viewport_pixels: (u32, u32),
    /// Place de chaque panneau dessiné à la dernière image.
    tab_rects: Vec<(Tab, egui::Rect)>,
    /// Place du viewport dans sa fenêtre (points d'écran).
    pub viewport_rect: egui::Rect,
    /// Le viewport a le focus clavier du jeu (survolé pendant la lecture, ou souris au jeu).
    pub game_focus: bool,
    /// Place de l'image du jeu, en points de sa fenêtre.
    pub game_rect: egui::Rect,
    /// La souris est sur le jeu.
    pub game_hovered: bool,
    /// À qui est la souris pendant la lecture.
    pub game_mouse: GameMouse,
    /// Captures d'écran (phase 220).
    shots: shots::ShotsUi,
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
    /// Panneau « Fidélité » (phase 192).
    pub fidelity: FidelityPanel,
    /// Panneau « Testeur » (phase 217).
    pub tester: TesterPanel,
    /// Essai « lequel est le vrai ? » (phase 195).
    pub blind: BlindPanel,
    /// Fenêtre « Joueurs et plantages » (phase 164).
    pub players: PlayersWindow,
    /// Fenêtre « Publier » (phase 214).
    pub publish: PublishWindow,
    /// Fenêtre « Serveur d'équipe ».
    pub team: team::TeamWindow,
    /// Panneau cinématique.
    pub cine: CinePanel,
    /// Panneau « Réflexion IA » (phase 44).
    pub reflection: ReflectionPanel,
    /// Panneau « Particules » (phase 23).
    pub particles: ParticlesPanel,
    pub layers: LayersPanel,
    /// Panneau « Instinct » (mini IA) (phase 67).
    pub body: body::BodySection,
    /// Section « Visage » d'un personnage (phase 200).
    pub face: face::FaceSection,
    /// Tenue en cours de réglage.
    pub clothes: clothes::ClothesSection,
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
    /// Panneau « Arbres » (phase 178).
    pub trees: TreesPanel,
    /// Panneau « Atelier » (phase 166).
    pub workshop: WorkshopPanel,
    /// Panneau « Créatures ».
    pub creatures: CreaturesPanel,
    /// Panneau « Pantin » (phase 80).
    pub pantin: PantinPanel,
    /// Panneau « Mods » (phase 86).
    pub mods: ModsPanel,
    /// Panneau « Chargement » (phase 180).
    pub loading: LoadingPanel,
    /// Panneau « Photo en objet » (phase 216).
    pub photo_object: PhotoObjectPanel,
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
    let mut list: Vec<_> = components.iter().collect();
    // Le lien au prefab a sa propre section.
    list.retain(|(n, _)| *n != "Name" && *n != se_ecs::PREFAB_LINK);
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
            show_display: false,
            reports: reports::ReportsWindow::default(),
            used_tab: None,
            prefs: Prefs::default(),
            prefs_loaded: false,
            dock_width: 0.0,
            toasts: Vec::new(),
            seen_said: 0,
            thumbs: Thumbs::default(),
            assets_shown: assets::Shown::default(),
            folders: folders::Folders::default(),
            field_edit: None,
            prefab_seen: None,
            learn: learn::LearnPanel::default(),
            ai_link: ai_link::AiLinkWindow::default(),
            hierarchy_filter: String::new(),
            light_meter: light_meter::LightMeterTool::default(),
            want_quality: false,
            matter: matter::MatterPicker::default(),
            liquid: liquid::LiquidPicker::default(),
            sky: sky::SkySection::default(),
            heavens: heavens::HeavensSection::default(),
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
            travel: travel::Travel::default(),
            assets_cache: Vec::new(),
            palette_source: None,
            hierarchy_shown: 0..0,
            hierarchy_selected: None,
            assets_refreshed: None,
            assets_scene: None,
            copied: None,
            journal_view_commands: false,
            viewport_pixels: (960, 540),
            tab_rects: Vec::new(),
            viewport_rect: egui::Rect::ZERO,
            game_focus: false,
            game_rect: egui::Rect::ZERO,
            game_hovered: false,
            game_mouse: GameMouse::default(),
            fps: 0.0,
            frame_times: std::collections::VecDeque::new(),
            want_frame_all: true,
            want_scene_view: true,
            seen_project: 0,
            welcome: WelcomePage::default(),
            pixel: PixelPanel::default(),
            deploy: DeployWindow::default(),
            fidelity: FidelityPanel::default(),
            tester: TesterPanel::default(),
            blind: BlindPanel::default(),
            players: PlayersWindow::default(),
            publish: PublishWindow::default(),
            team: team::TeamWindow::default(),
            cine: CinePanel::default(),
            reflection: ReflectionPanel::default(),
            shots: shots::ShotsUi::default(),
            particles: ParticlesPanel::default(),
            layers: LayersPanel::default(),
            body: body::BodySection::default(),
            face: face::FaceSection::default(),
            clothes: clothes::ClothesSection::default(),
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
            trees: TreesPanel::default(),
            workshop: WorkshopPanel::default(),
            creatures: CreaturesPanel::default(),
            pantin: PantinPanel::default(),
            mods: ModsPanel::default(),
            loading: LoadingPanel::default(),
            photo_object: PhotoObjectPanel::default(),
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

impl EditorUi {
    /// Dessine toute l'interface pour une image.
    pub fn show(&mut self, ui: &mut Ui, state: &mut EditorState, viewport: &mut Viewport) {
        state.settle_selection();
        state.follow_outline();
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
        self.follow_prefs(ui.ctx(), state);
        self.follow_messages(ui.ctx(), state);
        let corner = ui.max_rect().right_bottom() - egui::vec2(18.0, 42.0);
        fx::toasts(ui.ctx(), &mut self.toasts, corner);
        if !self.os_windows.contains(&Tab::Viewport) {
            self.shot_card(ui.ctx(), state);
        }
        self.tab_rects.clear();
        self.game_mouse.begin();
        self.sync_game_tab(state);
        if self.seen_project != state.project_generation {
            // Projet ouvert par l'IA (outils `create_project`, `open_project`…).
            self.project_changed(state);
        }
        if !self.welcome.open {
            let target = viewport.orbit.unwrap_or_default().target.as_vec3();
            self.photo_object_frame(ui.ctx(), state, target.with_y(0.0));
        }
        if self.welcome.open {
            self.welcome_ui(ui, state);
            self.ai_link_window(ui.ctx(), state);
            self.unsaved_windows(ui.ctx(), state);
            if self.show_display {
                self.display_window(ui.ctx(), state);
            }
            if self.show_settings {
                self.settings_window(ui.ctx(), state);
            }
            self.reports_window(ui.ctx(), state);
            return;
        }
        self.shortcuts(ui, state, viewport);
        if state.game_apart().is_some() {
            // Redit par le panneau du jeu s'il est à l'écran.
            self.game_focus = false;
            self.game_hovered = false;
        }
        egui::Panel::top("menubar")
            .frame(
                egui::Frame::new()
                    .fill(color::app_bg())
                    .inner_margin(Margin::symmetric(8, 4)),
            )
            .show(ui, |ui| self.menubar(ui, state));
        egui::Panel::top("toolbar")
            .frame(
                egui::Frame::new()
                    .fill(color::app_bg())
                    .inner_margin(Margin::symmetric(8, 4)),
            )
            .show(ui, |ui| self.toolbar(ui, state));
        egui::Panel::bottom("statusbar")
            .frame(
                egui::Frame::new()
                    .fill(color::app_bg())
                    .inner_margin(Margin::symmetric(10, 3)),
            )
            .show(ui, |ui| self.statusbar(ui, state));
        self.tutorial_panel(ui, state);
        self.learn_panel(ui, state);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(color::app_bg()))
            .show(ui, |ui| {
                let style = dock_style(ui.style());
                let mut dock = std::mem::replace(&mut self.dock, DockState::new(vec![]));
                let width = ui.available_width();
                if (width - self.dock_width).abs() > 0.5 {
                    let new = self.dock_width < 1.0;
                    keep_sides(&mut dock, if new { width } else { self.dock_width }, width);
                    self.dock_width = width;
                }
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
        if self.show_display {
            self.display_window(ui.ctx(), state);
        }
        self.reports_window(ui.ctx(), state);
        let tab = self.dock.find_active_focused().map(|(_, tab)| *tab);
        if let Some(tab) = tab.filter(|_| tab != self.used_tab) {
            self.used_tab = Some(tab);
            state.used(tab.title());
        }
        self.ai_link_window(ui.ctx(), state);
        self.deploy.show(ui.ctx(), state);
        self.players.show(ui.ctx(), state);
        self.publish.show(ui.ctx(), state);
        state.team.files.editing = self.code.unsaved_file(state);
        self.team.show(ui.ctx(), state);
        self.collab.show(ui.ctx(), state);
        if self.show_shortcuts {
            self.shortcuts_window(ui.ctx());
        }
        self.compat_window(ui.ctx(), state);
        self.new_scene_window(ui.ctx(), state);
        self.folder_windows(ui.ctx(), state);
        self.unsaved_windows(ui.ctx(), state);
        self.play_changes_window(ui.ctx(), state);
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
        self.follow_prefs(ui.ctx(), state);
        self.shortcuts(ui, state, viewport);
        if tab == Tab::Viewport {
            self.shot_card(ui.ctx(), state);
        }
        if tab == Tab::Game {
            // Rien que le jeu, comme chez un joueur.
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::BLACK))
                .show(ui, |ui| {
                    let mut viewer = Viewer {
                        ui_state: self,
                        state,
                        viewport,
                    };
                    viewer.game_ui(ui);
                });
            self.current_window = None;
            return;
        }
        egui::Panel::bottom("window_status")
            .frame(
                egui::Frame::new()
                    .fill(color::app_bg())
                    .inner_margin(Margin::symmetric(10, 3)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(
                            "Ctrl+Maj+D : ramener · Ctrl+Maj+→ / ← : changer d'écran",
                        )
                        .color(color::muted())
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
                    .fill(color::panel())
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
        for entry in &mut entries {
            if entry.action == PaletteAction::Shot {
                entry.shortcut = self.prefs.shot.shortcut.to_string().into();
            }
        }
        for crate::outline::Row { id, .. } in state.outline().rows().to_vec() {
            let name = entity_name(state, id);
            entries.push(PaletteEntry {
                label: format!(
                    "Objet : {} #{id}",
                    if name.is_empty() { "(sans nom)" } else { &name }
                ),
                group: "Objet",
                shortcut: "".into(),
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
                    shortcut: "".into(),
                    action: PaletteAction::Open(path.clone()),
                });
            }
        }
        entries
    }

    /// Exécute une action de la palette ou d'un raccourci.
    pub fn run(&mut self, action: PaletteAction, state: &mut EditorState) {
        state.used_action(&action);
        match action {
            PaletteAction::Welcome => self.welcome.show(),
            PaletteAction::MakeMultiplayer => self.make_multiplayer(state),
            PaletteAction::PlayMultiplayer => self.play_multiplayer(state),
            PaletteAction::NewScene => self.request_discard(DiscardAction::NewScene, state),
            PaletteAction::Save => self.save(state),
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
                self.dock = layout(self.prefs.simple);
                self.dock_width = 0.0;
            }
            PaletteAction::TestGame => {
                self.focus_tab(Tab::Tester);
                let running = state.tester().progress(&state.assets_root.clone()).running;
                if running.is_none()
                    && let Err(e) = state.test_my_game(se_tester::Options::default())
                {
                    state.say(Severity::Error, e);
                }
            }
            PaletteAction::Focus(tab) => self.focus_tab(tab),
            PaletteAction::Detach(tab) => self.detach(tab),
            PaletteAction::Attach(tab) => self.attach(tab),
            PaletteAction::DetachActive => match self.current_window {
                Some(Tab::Game) => state.set_play_place(PlayPlace::Beside),
                Some(tab) => self.attach(tab),
                None => match self.dock.find_active_focused().map(|(_, tab)| *tab) {
                    Some(Tab::Game) => state.set_play_place(PlayPlace::Window),
                    Some(tab) => self.detach(tab),
                    None => {}
                },
            },
            PaletteAction::MoveScreen(step) => {
                self.window_requests.push(WindowRequest::MoveToScreen {
                    tab: self.current_window,
                    step,
                });
            }
            PaletteAction::Play => self.play(state),
            PaletteAction::Pause => state.pause(),
            PaletteAction::Step => self.step(state),
            PaletteAction::Stop => state.stop(),
            PaletteAction::Build => self.export(state, EditorState::build),
            PaletteAction::Settings => self.show_settings = true,
            PaletteAction::Reports => self.reports.show(),
            PaletteAction::Collisions => {
                se_physics::CollisionView::toggle(&mut state.engine.world);
            }
            PaletteAction::DetailZones => {
                se_detail::DetailView::toggle(&mut state.engine.world);
            }
            PaletteAction::LightBake => state.toggle_light_bake(),
            PaletteAction::LightMeter => self.light_meter.toggle(),
            PaletteAction::SortView => state.toggle_sort_view(),
            PaletteAction::Quality => self.want_quality = true,
            PaletteAction::Shot => self.take_shot(state),
            PaletteAction::ShotSettings => self.shots.want_menu = true,
            PaletteAction::WheelLoads => {
                se_vehicle::WheelView::toggle(&mut state.engine.world);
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

    /// Montre le panneau `tab`, ouvert au besoin.
    pub fn focus_tab(&mut self, tab: Tab) {
        if self.os_windows.contains(&tab) {
            self.window_requests.push(WindowRequest::Focus(tab));
            return;
        }
        match self.dock.find_tab(&tab) {
            Some(path) => {
                let _ = self.dock.set_active_tab(path);
            }
            // Au centre, comme dans la disposition complète : la première feuille est la colonne
            // étroite des objets.
            None => match self.dock.find_tab(&Tab::Viewport) {
                Some(path) if tab != Tab::Workshop => {
                    self.dock.set_focused_node_and_surface(path.node_path());
                    self.dock.push_to_focused_leaf(tab);
                }
                _ => self.dock.push_to_first_leaf(tab),
            },
        }
    }

    fn shortcuts_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_shortcuts;
        let shot = self.prefs.shot.shortcut.to_string();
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
                    .position(|(_, _, group)| *group == "Scène")
                    .unwrap_or(SHORTCUTS.len());
                let (left, right) = SHORTCUTS.split_at(middle);
                ui.horizontal_top(|ui| {
                    shortcut_list(ui, "shortcuts_left", left, &shot);
                    ui.add_space(24.0);
                    shortcut_list(ui, "shortcuts_right", right, &shot);
                });
            });
        self.show_shortcuts = open;
    }

    #[allow(clippy::too_many_lines)]
    fn shortcuts(&mut self, ui: &mut Ui, state: &mut EditorState, viewport: &mut Viewport) {
        // Même pendant une saisie ou une partie.
        if self.shot_keys(ui, state) {
            return;
        }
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
            push(!cmd && !shift && k(egui::Key::F), PaletteAction::FrameSelection);
            push(!cmd && shift && k(egui::Key::F), PaletteAction::Frame);
            push(k(egui::Key::F1), PaletteAction::Shortcuts);
            push(k(egui::Key::F9), PaletteAction::Collisions);
            push(!cmd && k(egui::Key::F4), PaletteAction::WheelLoads);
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
        let (mut actions, mut nudge, fine, escape, cycle) = keys;
        if self.travel.busy() {
            // Pendant que la souris déplace la vue, ces touches font avancer.
            actions.retain(|a| !matches!(a, PaletteAction::Tool(_)));
            nudge = (0, 0);
        }
        // La fenêtre du jeu ne montre pas la scène : ses touches n'y changent rien.
        let game_only = self.current_window == Some(Tab::Game);
        if game_only && state.mode() != PlayMode::Playing {
            actions.retain(|a| {
                matches!(
                    a,
                    PaletteAction::Play
                        | PaletteAction::Stop
                        | PaletteAction::Pause
                        | PaletteAction::Step
                )
            });
            for action in actions {
                self.run(action, state);
            }
            return;
        }
        if state.mode() == PlayMode::Playing
            && (self.game_focus || game_only)
            && self.current_window == self.game_window(state)
        {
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
        // Échap ferme d'abord le sélecteur de couleur ou le menu ouvert : l'objet reste choisi.
        if escape && !egui::Popup::is_any_open(ui.ctx()) {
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
        if nudge != (0, 0) && !state.playing_in_scene() {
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

    /// Lance le jeu et montre la vue, même depuis l'onglet Code.
    fn play(&mut self, state: &mut EditorState) {
        self.code.save_if_dirty(state);
        state.play();
        self.game_mouse.play();
        if state.game_apart().is_some() {
            self.sync_game_tab(state);
            self.focus_tab(Tab::Game);
        } else {
            self.focus_tab(Tab::Viewport);
        }
    }

    fn step(&mut self, state: &mut EditorState) {
        self.code.save_if_dirty(state);
        state.step(1);
    }

    /// « Enregistrer » : la scène et le script ouvert.
    fn save(&mut self, state: &mut EditorState) {
        self.code.save_if_dirty(state);
        state.save_scene();
    }

    /// Exporte le jeu tel qu'il est à l'écran : le script et la scène ouverts sont enregistrés
    /// d'abord, car l'export lit les fichiers du projet.
    fn export(&mut self, state: &mut EditorState, build: fn(&mut EditorState)) {
        self.code.save_if_dirty(state);
        if state.save_before_export() {
            build(state);
        }
    }

    fn make_multiplayer(&mut self, state: &mut EditorState) {
        self.code.save_if_dirty(state);
        match state.make_multiplayer(None, false) {
            Ok(message) => state.say(Severity::Info, message),
            Err(e) => state.say(Severity::Error, e),
        }
        self.focus_tab(Tab::Console);
    }

    fn play_multiplayer(&mut self, state: &mut EditorState) {
        self.code.save_if_dirty(state);
        match state.play_multiplayer(crate::multiplayer::DEFAULT_PLAYERS) {
            Ok(message) => state.say(Severity::Info, message),
            Err(e) => {
                state.say(Severity::Error, e);
                self.focus_tab(Tab::Console);
            }
        }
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
                    .color(color::muted())
                    .small(),
            );
        });
        match (state.mcp_url(), &state.mcp_error) {
            (Some(url), _) => {
                ui.label(
                    RichText::new(format!("● actif : {url}"))
                        .color(color::ok())
                        .monospace(),
                );
            }
            (None, Some(e)) => {
                ui.label(RichText::new(format!("● {e}")).color(color::error()));
            }
            (None, None) => {
                ui.label(RichText::new("● arrêté").color(color::muted()));
            }
        }
        ui.add_space(8.0);
        theme::section(ui, "Clients autorisés");
        let mut remove = None;
        for (index, client) in state.mcp_config.clients.iter_mut().enumerate() {
            egui::Frame::new()
                .fill(color::panel_header())
                .stroke(Stroke::new(1.0, color::border()))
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
                        ui.label(RichText::new(masked).monospace().color(color::muted()));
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
                    .color(color::muted())
                    .small(),
            );
        }
        if let Some((msg, at)) = &self.copied
            && at.elapsed() < Duration::from_secs(3)
        {
            ui.label(RichText::new(format!("✓ {msg}")).color(color::ok()));
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if theme::accent_button(ui, "Enregistrer et appliquer").clicked() {
                state.save_mcp_config();
            }
            ui.label(
                RichText::new(state.mcp_config_path.display().to_string())
                    .monospace()
                    .color(color::muted())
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
            Tab::Fidelity => self.fidelity_ui(ui),
            Tab::Tester => self.tester_ui(ui),
            Tab::Game => self.game_ui(ui),
            Tab::Cinematic => self.cine_ui(ui),
            Tab::Reflection => self.reflection_ui(ui),
            Tab::Particles => self.particles_ui(ui),
            Tab::Layers => self.layers_ui(ui),
            Tab::Code => self.code_ui(ui),
            Tab::Git => self.git_ui(ui),
            Tab::UiEditor => self.ui_editor_ui(ui),
            Tab::Semis => self.semis_ui(ui),
            Tab::Patine => self.patine_ui(ui),
            Tab::Trees => self.trees_ui(ui),
            Tab::Pantin => self.pantin_ui(ui),
            Tab::Mods => self.mods_ui(ui),
            Tab::Workshop => self.workshop_ui(ui),
            Tab::Creatures => self.creatures_ui(ui),
            Tab::Loading => self.loading_ui(ui),
            Tab::PhotoObject => self.photo_object_ui(ui),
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

impl EditorUi {
    /// La vue de la scène glisse encore vers un cadrage.
    #[must_use]
    pub fn view_gliding(&self) -> bool {
        self.travel.gliding()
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
        painter.rect_filled(rect, theme::CONTROL_RADIUS, color::viewport());
        if let Some(id) = self.viewport.texture_id {
            egui::Image::new((id, rect.size()))
                .corner_radius(theme::CONTROL_RADIUS)
                .paint_at(ui, rect);
        }
        let apart = self.state.game_apart().is_some();
        let playing = self.state.playing_in_scene();
        self.viewport.seen(response.hovered() || response.dragged());
        let aim = if apart {
            Aim::default()
        } else {
            self.game_input(ui, &response, rect)
        };
        self.mode_badge(&painter, rect, apart);
        let watching = self.viewport.is_3d && self.state.sort_view.is_some();
        if playing && watching {
            // La souris est à la vue libre du tri.
        } else if playing {
            self.mouse_hint(&painter, rect);
        } else {
            self.coming_note(&painter, rect);
        }
        if !playing {
            self.drop_asset_ui(ui, &response, rect);
        }
        if self.viewport.is_3d {
            self.viewport_3d_ui(ui, &response, rect);
            self.state.team.bugs.seen = self.viewport.orbit.as_ref().map(|o| {
                let deep = Some((o.eye(), o.target, o.fov_y));
                (Spot { deep, flat: None }, true)
            });
            return;
        }
        // Phase 225 : endroit d'un bug.
        if let Some((center, height)) = self.state.team.bugs.take_look().and_then(|s| s.flat) {
            self.viewport.camera = se_render::Camera2d::new(center, height);
            self.ui_state.want_frame_all = false;
            self.ui_state.want_scene_view = false;
        }
        let flat = Some((
            self.viewport.camera.position,
            self.viewport.camera.view_height,
        ));
        self.state.team.bugs.seen = Some((Spot { deep: None, flat }, false));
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
        let aspect = rect.width() / rect.height().max(1.0);
        if std::mem::take(&mut self.ui_state.want_frame_selection) {
            if self.state.selected.is_some() {
                self.glide(ui, |v| {
                    let state = &*v.state;
                    v.viewport.frame_sprites(|id| state.is_selected(id), aspect);
                });
            } else {
                self.ui_state.want_frame_all = true;
            }
        }
        if self.ui_state.want_frame_all && self.viewport.has_content_2d() {
            // À l'ouverture d'une scène, la vue est tout de suite en place.
            if std::mem::take(&mut self.ui_state.want_scene_view) {
                self.viewport.frame_all(aspect);
            } else {
                self.glide(ui, |v| v.viewport.frame_all(aspect));
            }
            self.ui_state.want_frame_all = false;
        }
        let travelling = self.begin_travel(ui, &response, rect);
        self.travel_2d(ui, &response, rect);
        self.follow_glide(ui);

        if !apart {
            self.game_clicks(&response, rect, aim);
        }
        if !playing {
            if !travelling {
                self.edit_2d(ui, &response, rect);
            }
            self.draw_selection_2d(&painter, rect);
        }
        self.view_controls(ui, rect);

        if self.ui_state.prefs.simple {
            return;
        }
        painter.text(
            rect.left_bottom() + egui::vec2(10.0, -8.0),
            egui::Align2::LEFT_BOTTOM,
            format!(
                "{:.1} m · ({:.1}, {:.1})",
                self.viewport.camera.view_height,
                self.viewport.camera.position.x,
                self.viewport.camera.position.y
            ),
            egui::FontId::monospace(11.0),
            color::muted(),
        );
    }

    /// Comment reprendre la souris quand le jeu vient de la prendre, ou comment la lui rendre.
    fn mouse_hint(&self, painter: &egui::Painter, rect: egui::Rect) {
        /// Durée du rappel, puis de son effacement (secondes).
        const HINT: (f32, f32) = (5.0, 0.6);
        let ctx = painter.ctx();
        let mouse = &self.ui_state.game_mouse;
        let id = egui::Id::unique("rappel_souris");
        let now = ctx.input(|i| i.time);
        let (text, shown) = if mouse.captured() {
            let since = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || now));
            let left = HINT.0 + HINT.1 - (now - since) as f32;
            let text = format!("{FREE_KEY} (la touche à gauche du 1) : reprendre la souris");
            (text, (left / HINT.1).clamp(0.0, 1.0))
        } else {
            ctx.data_mut(|d| d.remove::<f64>(id));
            let text = "Clique dans le jeu pour lui donner la souris et le clavier";
            (text.to_owned(), if mouse.waiting() { 1.0 } else { 0.0 })
        };
        if shown <= 0.0 {
            return;
        }
        Self::note(painter, rect, text, shown);
    }

    /// Modèles de la scène encore en route, comptés au bas de la vue.
    fn coming_note(&self, painter: &egui::Painter, rect: egui::Rect) {
        let text = match self.viewport.coming() {
            Some((here, asked)) if here < asked => {
                format!("Modèles de la scène : {here} sur {asked}")
            }
            Some(_) => "Préparation de la vue 3D".to_owned(),
            None => return,
        };
        // Au-dessus du rappel des gestes.
        let above = rect.with_max_y(rect.bottom() - 28.0);
        Self::note(painter, above, text, 1.0);
    }

    /// Une ligne au bas de la vue ; `shown` : de 0 (effacée) à 1.
    fn note(painter: &egui::Painter, rect: egui::Rect, text: String, shown: f32) {
        let ink = color::text().gamma_multiply(shown);
        let font = egui::FontId::proportional(13.0);
        let galley = painter.layout(text, font, ink, rect.width() - 40.0);
        let size = galley.size() + egui::vec2(24.0, 14.0);
        let area = egui::Align2::CENTER_BOTTOM
            .anchor_size(rect.center_bottom() - egui::vec2(0.0, 24.0), size);
        painter.rect_filled(area, 12.0, color::panel().gamma_multiply(0.9 * shown));
        painter.galley(area.min + egui::vec2(12.0, 7.0), galley, ink);
    }

    /// État du jeu et outil, en haut à droite : le haut à gauche est la place habituelle du score.
    /// Pendant la partie, un cadre lumineux entoure la vue.
    fn mode_badge(&mut self, painter: &egui::Painter, rect: egui::Rect, apart: bool) {
        let playing = self.state.playing_in_scene();
        let ctx = painter.ctx().clone();
        let live = ctx.animate_bool_with_time(
            egui::Id::unique("cadre_jeu"),
            playing,
            2.0 * ctx.global_style().animation_time,
        );
        fx::live_frame(painter, rect, live);
        let (label, dot) = match self.state.mode() {
            PlayMode::Playing if apart => (live_label("En direct", self.state), color::accent()),
            PlayMode::Paused if apart => (live_label("En pause", self.state), color::warn()),
            PlayMode::Edit => (
                format!(
                    "{} · {}",
                    self.ui_state.tool.label(),
                    self.ui_state.tool.key()
                ),
                color::muted(),
            ),
            PlayMode::Playing => ("Le jeu tourne".to_owned(), color::accent()),
            PlayMode::Paused => ("En pause".to_owned(), color::warn()),
        };
        // Dans une vue étroite, l'outil cacherait le score : la barre d'outils le montre déjà.
        if self.state.mode() != PlayMode::Edit || rect.width() >= 260.0 {
            badge(
                painter,
                rect.right_top() + egui::vec2(-10.0, 10.0),
                &label,
                dot,
            );
        }
        if playing || rect.width() < 600.0 {
            return;
        }
        let empty = self.state.known_outline().rows().is_empty();
        let text = if empty {
            "La scène est vide : glisse un modèle depuis Fichiers, ou clique sur « Ajouter »"
        } else {
            &self.travel_hint()
        };
        let galley = painter.layout_no_wrap(
            text.to_owned(),
            egui::FontId::proportional(12.0),
            color::muted(),
        );
        if galley.size().x > rect.width() - 40.0 {
            return;
        }
        let place = if empty {
            rect.center()
        } else {
            rect.right_bottom() - egui::vec2(galley.size().x / 2.0 + 20.0, 20.0)
        };
        let area = egui::Rect::from_center_size(place, galley.size() + egui::vec2(20.0, 10.0));
        painter.rect_filled(area, 12.0, color::panel().gamma_multiply(0.82));
        painter.galley(area.min + egui::vec2(10.0, 5.0), galley, color::muted());
    }

    fn hierarchy_ui(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let empty = self.state.known_outline().rows().is_empty();
            let is_3d = self.viewport.is_3d;
            let at = if is_3d {
                // Posé sur le sol de la vue (un cube fait 1 m de haut).
                let target = self.viewport.orbit.unwrap_or_default().target;
                glam::DVec3::new(target.x, target.y.max(0.5), target.z)
            } else {
                self.viewport.camera.position.extend(0.0).as_dvec3()
            };
            let mut create = None;
            let add = fx::icon_text_button(ui, Icon::Plus, "Ajouter")
                .on_hover_text("Ajoute un carré (2D) ou un cube (3D) au centre de la vue");
            tutorial::spotlight(ui.ctx(), self.state, Target::AddEntity, &add);
            if add.clicked() {
                create = Some(if is_3d {
                    ObjectKind::Cube
                } else {
                    ObjectKind::Square
                });
            }
            let other = ui.menu_button("Autres", |ui| {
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
                let soil = (empty || is_3d) && self.soil_create_ui(ui);
                let bearing = (empty || is_3d) && self.structure_create_ui(ui);
                let wind = (empty || is_3d) && self.wind_create_ui(ui);
                let electric = (empty || is_3d) && self.electric_create_ui(ui);
                let gas = (empty || is_3d) && self.gas_create_ui(ui);
                let machine = (empty || is_3d) && self.machine_create_ui(ui);
                if liquid
                    || broken
                    || soil
                    || bearing
                    || wind
                    || electric
                    || gas
                    || machine
                    || create.is_some()
                {
                    ui.close();
                }
            });
            tutorial::spotlight(ui.ctx(), self.state, Target::Other, &other.response);
            if let Some(kind) = create {
                self.state.create_object(kind, at);
            }
            // Un bloc grisé ne passe pas à la ligne tout seul.
            if ui.available_size_before_wrap().x < ui.spacing().interact_size.y + 6.0 {
                ui.end_row();
            }
            ui.add_enabled_ui(self.state.selected.is_some(), |ui| {
                if fx::icon_button(ui, Icon::Trash, "Supprimer").clicked() {
                    self.state.delete_selected();
                }
            });
        });
        fx::search_field(
            ui,
            &mut self.ui_state.hierarchy_filter,
            "Chercher un objet…",
        );
        ui.add_space(4.0);
        let filter = self.ui_state.hierarchy_filter.clone();
        // Phase 146 : seules les lignes visibles sont dessinées, quelle que soit la scène.
        let count = self.state.hierarchy_len(&filter);
        if count == 0 {
            let (title, text) = if filter.is_empty() {
                (
                    "Aucun objet",
                    "Clique sur « Ajouter », ou glisse un modèle depuis Fichiers vers la scène.",
                )
            } else {
                ("Aucun résultat", "Aucun objet ne porte ce nom.")
            };
            fx::empty_state(ui, Icon::Cube, title, text);
        }
        // La hauteur vraie d'une ligne : sinon la liste défile à côté.
        let height = (ui.text_style_height(&egui::TextStyle::Button)
            + 2.0 * ui.spacing().button_padding.y)
            .max(ui.spacing().interact_size.y);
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
                        .color(color::muted())
                        .small()
                } else {
                    RichText::new(format!("{} · #{id}", watchers.join(", ")))
                        .color(color::accent())
                        .small()
                };
                let r = ui
                    .horizontal(|ui| {
                        ui.add_space(depth as f32 * 14.0);
                        if row.parent && filter.is_empty() {
                            let folded = self.state.known_outline().is_folded(id);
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
                        let (area, _) =
                            ui.allocate_exact_size(egui::vec2(16.0, height), Sense::hover());
                        let icon = self
                            .state
                            .entity(id)
                            .map_or(Icon::Square, |e| object_icon(&self.state.engine.world, e));
                        let icon = if icon == Icon::Square && row.parent {
                            Icon::Folder
                        } else {
                            icon
                        };
                        let ink = if selected {
                            color::accent()
                        } else {
                            color::muted()
                        };
                        icons::paint(
                            ui.painter(),
                            egui::Rect::from_center_size(area.center(), egui::Vec2::splat(15.0)),
                            icon,
                            ink,
                        );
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
                        egui::Stroke::new(1.5, color::accent()),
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
                    "Glisser sur un autre objet pour l'y attacher ; dans le vide sous la \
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
            self.settle_fields(None);
            fx::empty_state(
                ui,
                Icon::Select,
                "Choisis un objet",
                "Clique sur un objet dans la scène ou dans la liste : ses réglages s'affichent ici.",
            );
            return;
        };
        let Some(entity) = self.state.entity(id) else {
            self.state.selected = None;
            return;
        };
        if self
            .ui_state
            .field_edit
            .as_ref()
            .is_some_and(|p| !p.is_on(id))
        {
            self.settle_fields(None);
        }
        let components = self
            .state
            .engine
            .registry
            .serialize_entity(&self.state.engine.world, entity)
            .unwrap_or_default();
        self.inspector_header(ui, id, entity, &components);
        self.prefab_ui(ui, id);
        self.bench_ui(ui, id, entity);
        self.soil_ui(ui, id, entity);
        self.machine_ui(ui, id, entity);

        let mut remove = None;
        for (name, value) in inspector_order(&components) {
            ui.add_space(6.0);
            egui::Frame::new()
                .fill(color::panel_header())
                .corner_radius(CornerRadius::same(theme::PANEL_RADIUS - 2))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    let mut open = egui::collapsing_header::CollapsingState::load_with_default_open(
                        ui.ctx(),
                        egui::Id::unique(("composant", name)),
                        // Une pièce de machine se règle au-dessus, en clair.
                        !name.starts_with("Machine"),
                    );
                    let article = crate::guides::help::for_component(name);
                    match component_header(ui, name, &mut open, article) {
                        Some(HeaderAsk::Remove) => remove = Some(name.clone()),
                        Some(HeaderAsk::Help(id)) => self.ui_state.open_help(id),
                        None => {}
                    }
                    // Champs clairs sur la carte.
                    ui.visuals_mut().widgets.inactive.bg_fill = color::panel();
                    ui.visuals_mut().widgets.inactive.weak_bg_fill = color::panel();
                    open.show_body_unindented(ui, |ui| {
                        ui.add_space(4.0);
                        self.component_ui(ui, id, entity, name, value);
                    });
                });
        }
        if let Some(name) = remove {
            self.state.component_on_selection(&name, None);
        }

        ui.add_space(6.0);
        self.photo_ui(ui, id, entity);
        self.body_ui(ui, id, entity);
        self.face_ui(ui, id, entity);
        self.clothes_offer(ui, id, entity);
        self.matter_ui(ui, id, entity);
        self.liquid_ui(ui, id, entity);
        self.sky_ui(ui, id, entity);
        self.gas_ui(ui, id, entity);
        self.heat_ui(ui, id, entity);
        self.electric_ui(ui, id, entity);
        self.destruction_ui(ui, id, entity);
        self.structure_ui(ui, id, entity);
        self.wind_ui(ui, id, entity);

        ui.add_space(8.0);
        self.add_component_ui(ui, id, &components);
    }

    /// Icône, nom et numéro de l'objet, puis les actions sur plusieurs objets.
    fn inspector_header(
        &mut self,
        ui: &mut Ui,
        id: EntityId,
        entity: se_ecs::entity::Entity,
        components: &se_ecs::SerializedComponents,
    ) {
        ui.horizontal(|ui| {
            icons::show(
                ui,
                object_icon(&self.state.engine.world, entity),
                22.0,
                color::accent(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("#{id}"))
                        .monospace()
                        .color(color::muted())
                        .small(),
                )
                .on_hover_text("Numéro de l'objet dans la scène");
                let Some(Value::String(name)) = components.get("Name") else {
                    ui.label(RichText::new("(sans nom)").color(color::muted()));
                    return;
                };
                let key = (id.0, "Name".to_owned());
                let buffer = self
                    .ui_state
                    .json_buffers
                    .entry(key.clone())
                    .or_insert_with(|| name.clone());
                let r = ui.add(
                    egui::TextEdit::singleline(buffer)
                        .hint_text("Nom de l'objet")
                        .font(theme::bold(15.0))
                        .margin(Margin::symmetric(8, 5))
                        .desired_width(f32::INFINITY),
                );
                if r.lost_focus() && *buffer != *name {
                    let value = json!(buffer.clone());
                    self.ui_state.json_buffers.remove(&key);
                    self.state.execute(Command::SetComponent {
                        id,
                        name: "Name".into(),
                        value,
                    });
                } else if !r.has_focus() {
                    buffer.clone_from(name);
                }
            });
        });
        let several = self.state.selection_len();
        if several > 1 {
            ui.label(
                RichText::new(format!(
                    "{several} objets sélectionnés : chaque réglage s'applique à tous"
                ))
                .color(color::accent()),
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
    }

    /// Réglages d'un composant.
    fn component_ui(
        &mut self,
        ui: &mut Ui,
        id: EntityId,
        entity: se_ecs::entity::Entity,
        name: &str,
        value: &Value,
    ) {
        let partial = match name {
            "Transform" => {
                self.transform_fields(ui, id, entity);
                return;
            }
            "Transform3d" => {
                self.transform3d_fields(ui, id, entity);
                return;
            }
            "Data" => {
                self.data_fields(ui, id, entity);
                true
            }
            "Clothes" => {
                self.clothes_ui(ui, id, entity);
                false
            }
            _ => {
                self.color_field(ui, id, entity, name);
                let skip: &[&str] = match name {
                    "Sprite" => &["color"],
                    "Model3d" => &["tint"],
                    _ => &[],
                };
                self.auto_fields(ui, id, name, value, skip)
            }
        };
        if partial || !self.ui_state.prefs.simple {
            egui::CollapsingHeader::new(RichText::new("Texte JSON").color(color::muted()).small())
                .id_salt(("json", id.0, name))
                .show(ui, |ui| self.json_editor(ui, id, name, value));
        }
    }

    fn add_component_ui(
        &mut self,
        ui: &mut Ui,
        id: EntityId,
        components: &se_ecs::SerializedComponents,
    ) {
        let mut missing: Vec<&str> = self
            .state
            .engine
            .registry
            .names()
            .into_iter()
            .filter(|n| !components.contains_key(*n) && !se_mcp::ENGINE_COMPONENTS.contains(n))
            .collect();
        if missing.is_empty() {
            return;
        }
        missing.sort_by_cached_key(|n| (names::family(n), names::title(n)));
        if components.contains_key("Script") {
            let more = fx::icon_text_button(ui, Icon::Code, "Ajouter un autre script")
                .on_hover_text(
                    "Un objet peut en avoir plusieurs : un par rôle (ouvrir, éclairer…)",
                );
            if more.clicked()
                && let Some(file) = self.state.add_script(id)
            {
                self.code_show(&file);
            }
            ui.add_space(4.0);
        } else {
            let button = fx::primary_button(ui, Some(Icon::Code), "Ajouter un script")
                .on_hover_text("Crée un script de départ et l'ouvre dans l'onglet Code");
            tutorial::spotlight(ui.ctx(), self.state, Target::AddScript, &button);
            if button.clicked()
                && let Some(file) = self.state.add_script(id)
            {
                self.code_show(&file);
            }
            ui.add_space(4.0);
        }
        // Un clic dans le champ de recherche ne doit pas refermer le menu.
        let stay = egui::containers::menu::MenuConfig::new()
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let button = egui::containers::menu::MenuButton::new("+ Ajouter un composant").config(stay);
        let (_, menu) = button.ui(ui, |ui| {
            ui.set_width(300.0);
            let filter = &mut self.ui_state.component_filter;
            let field = fx::search_field(ui, filter, "Chercher : son, lumière, porte…");
            // Lu avant de reprendre le clavier : la demande efface l'information.
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            // Ouvert : on peut taper tout de suite.
            if ui.memory(|m| m.focused().is_none()) {
                field.request_focus();
            }
            let found: Vec<&str> = missing
                .into_iter()
                .filter(|name| {
                    let family = names::family(name).title();
                    matches(&format!("{} {name} {family}", names::title(name)), filter)
                })
                .collect();
            let mut chosen = found.first().copied().filter(|_| enter);
            egui::ScrollArea::vertical()
                .max_height(420.0)
                .show(ui, |ui| {
                    let mut family = None;
                    for name in found {
                        let of = names::family(name);
                        if family != Some(of) {
                            family = Some(of);
                            ui.add_space(6.0);
                            theme::section(ui, of.title());
                        }
                        let r = ui.horizontal(|ui| {
                            icons::show(ui, names::icon(name), 16.0, color::muted());
                            ui.add(
                                egui::Button::new((names::title(name), egui::Atom::grow()))
                                    .frame_when_inactive(false)
                                    .min_size(egui::vec2(ui.available_width(), 0.0)),
                            )
                        });
                        if r.inner.on_hover_text(name).clicked() {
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
        if menu.is_none() {
            self.ui_state.component_filter.clear();
        }
    }

    fn transform_fields(&mut self, ui: &mut Ui, id: EntityId, entity: se_ecs::entity::Entity) {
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

    fn transform3d_fields(&mut self, ui: &mut Ui, id: EntityId, entity: se_ecs::entity::Entity) {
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
    fn data_fields(&mut self, ui: &mut Ui, id: EntityId, entity: se_ecs::entity::Entity) {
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
                        ui.label(names::field(key)).on_hover_text(key.as_str());
                        responses.push(ui.checkbox(on, if *on { "oui" } else { "non" }));
                        ui.end_row();
                    } else if let Some(mut number) = value.as_f64() {
                        ui.label(names::field(key)).on_hover_text(key.as_str());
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
        entity: se_ecs::entity::Entity,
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
        entity: se_ecs::entity::Entity,
        component: &'static str,
        before: T,
        after: T,
        responses: &[egui::Response],
    ) where
        T: se_ecs::component::Component<Mutability = se_ecs::component::Mutable>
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
            drag.touched.clear();
        }
        if changed
            && let (Ok(before), Ok(after)) =
                (serde_json::to_value(&before), serde_json::to_value(&after))
        {
            changed_fields(&before, &after, "", &mut drag.touched);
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
            let touched = std::mem::take(&mut drag.touched);
            commit_component(self.state, id, component, &original, &touched);
        } else if drag.id == key && matches!(component, "Transform" | "Transform3d") {
            self.state.hold(id);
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
                            .color(color::error())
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
                    .color(color::muted())
                    .small(),
            );
        });
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for line in &self.state.console {
                    let c = match line.severity {
                        Severity::Info => color::text(),
                        Severity::Warn => color::warn(),
                        Severity::Error => color::error(),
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
                            Ok(s) => (s.clone(), color::text()),
                            Err(s) => (s.clone(), color::error()),
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!("#{}", e.seq))
                                    .monospace()
                                    .color(color::muted()),
                            );
                            ui.label(RichText::new(e.source.to_string()).color(color::accent()));
                            ui.label(
                                RichText::new(format!("{:?}", e.action).to_lowercase())
                                    .color(color::muted()),
                            );
                            ui.label(RichText::new(text).color(c));
                        });
                    }
                } else {
                    if self.state.mcp_log.is_empty() {
                        ui.label(
                            RichText::new("Aucun appel MCP pour l'instant.").color(color::muted()),
                        );
                    }
                    for e in self.state.mcp_log.entries() {
                        let (text, c) = match &e.result {
                            Ok(s) => (s.clone(), color::ok()),
                            Err(s) => (s.clone(), color::error()),
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!("#{}", e.seq))
                                    .monospace()
                                    .color(color::muted()),
                            );
                            ui.label(RichText::new(&e.client).color(color::accent()));
                            ui.label(RichText::new(&e.tool).monospace().strong());
                            let mut params = e.params.to_string();
                            if params.len() > 120 {
                                params =
                                    format!("{}…", params.chars().take(120).collect::<String>());
                            }
                            ui.label(
                                RichText::new(params)
                                    .monospace()
                                    .color(color::muted())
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
/// `shot` : raccourci choisi pour les captures.
fn shortcut_list(ui: &mut Ui, id: &str, shortcuts: &[(&str, &str, &str)], shot: &str) {
    let mut group = "";
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([24.0, 6.0])
        .show(ui, |ui| {
            for (keys, label, of) in shortcuts {
                if *of != group {
                    group = of;
                    ui.label(
                        RichText::new(of.to_uppercase())
                            .color(color::muted())
                            .small(),
                    );
                    ui.end_row();
                }
                let keys = if *label == SHOT { shot } else { keys };
                ui.label(RichText::new(keys).monospace().color(color::accent()));
                ui.label(*label);
                ui.end_row();
            }
        });
}

/// Demande faite dans le titre d'une carte de composant.
enum HeaderAsk {
    Remove,
    Help(&'static str),
}

/// Titre d'une carte de composant : cliquer dessus la replie.
fn component_header(
    ui: &mut Ui,
    name: &str,
    open: &mut egui::collapsing_header::CollapsingState,
    article: Option<&'static crate::guides::help::Article>,
) -> Option<HeaderAsk> {
    let height = ui.spacing().interact_size.y + 6.0;
    let mut ask = None;
    ui.horizontal(|ui| {
        let bubble = if article.is_some() { 30.0 } else { 0.0 };
        let width = (ui.available_width() - height - 14.0 - bubble).max(40.0);
        let (rect, r) = ui.allocate_exact_size(egui::vec2(width, height), Sense::click());
        let title = names::title(name);
        let verb = if open.is_open() {
            "Replier"
        } else {
            "Déplier"
        };
        r.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{verb} {title}"))
        });
        let hover = ui
            .ctx()
            .animate_bool_responsive(r.id.with("survol"), r.hovered() || r.has_focus());
        let ink = color::muted().lerp_to_gamma(color::accent(), hover);
        let painter = ui.painter();
        let icon = |x: f32| {
            egui::Rect::from_center_size(
                rect.left_center() + egui::vec2(x, 0.0),
                egui::Vec2::splat(17.0),
            )
        };
        icons::paint(painter, icon(9.0), names::icon(name), ink);
        let room = width - 26.0 - 24.0;
        let text = fx::short_text(painter, &title, theme::bold(13.5), color::text(), room);
        let after = 26.0 + text.size().x + 12.0;
        painter.galley(
            rect.left_center() + egui::vec2(26.0, -text.size().y / 2.0),
            text,
            color::text(),
        );
        draw_fold_arrow(ui, icon(after), !open.is_open(), r.hovered());
        if r.clicked() {
            open.toggle(ui);
        }
        r.on_hover_text(name);
        if let Some(article) = article
            && learn::help_button(ui, article).clicked()
        {
            ask = Some(HeaderAsk::Help(article.id));
        }
        if fx::icon_button(ui, Icon::Close, "Retirer le composant").clicked() {
            ask = Some(HeaderAsk::Remove);
        }
    });
    ask
}

/// Icône d'un objet, d'après ce qu'il porte.
fn object_icon(world: &se_ecs::world::World, entity: se_ecs::entity::Entity) -> Icon {
    use se_ecs as e;
    if world.get::<e::Camera3d>(entity).is_some() {
        Icon::Camera
    } else if world.get::<e::DirectionalLight>(entity).is_some()
        || world.get::<e::PointLight>(entity).is_some()
    {
        Icon::Sun
    } else if world.get::<e::Model3d>(entity).is_some() {
        Icon::Cube
    } else if world.get::<e::Sprite>(entity).is_some() {
        Icon::Image
    } else if world.get::<e::UiLabel>(entity).is_some() {
        Icon::Text
    } else {
        Icon::Square
    }
}

/// Pastille sur la vue : un point de couleur et un texte.
fn badge(painter: &egui::Painter, right_top: egui::Pos2, text: &str, dot: Color32) {
    let galley = painter.layout_no_wrap(
        text.to_owned(),
        egui::FontId::proportional(12.0),
        color::text(),
    );
    let size = galley.size() + egui::vec2(32.0, 10.0);
    let rect = egui::Align2::RIGHT_TOP.anchor_size(right_top, size);
    painter.rect_filled(rect, 12.0, color::panel().gamma_multiply(0.82));
    painter.circle_filled(rect.left_center() + egui::vec2(12.0, 0.0), 3.5, dot);
    painter.galley(rect.min + egui::vec2(22.0, 5.0), galley, color::text());
}

/// « En direct · 2 changements » : ce que la personne a changé pendant que le jeu tourne.
fn live_label(mode: &str, state: &EditorState) -> String {
    match state.live_edit_count() {
        0 => mode.to_owned(),
        n => format!("{mode} · {}", se_command::count(n, "changement")),
    }
}

/// Triangle d'une branche de l'arbre : vers la droite repliée, vers le bas dépliée.
fn draw_fold_arrow(ui: &Ui, area: egui::Rect, folded: bool, hovered: bool) {
    let center = area.center();
    let points = if folded {
        [(-2.5, -4.0), (3.0, 0.0), (-2.5, 4.0)]
    } else {
        [(-4.0, -2.5), (4.0, -2.5), (0.0, 3.0)]
    };
    let fill = if hovered {
        color::text()
    } else {
        color::muted()
    };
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
    let red = color::axis_x();
    let green = color::axis_y();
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
                color::accent().gamma_multiply(0.6),
            );
        }
        GizmoTool::Rotate => {
            painter.circle_stroke(center, len, Stroke::new(2.0, color::accent()));
            painter.line_segment([center, center + x_axis * len], Stroke::new(1.5, red));
            painter.circle_filled(center + x_axis * len, 5.0, color::accent());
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
                color::accent(),
            );
        }
    }
}

/// Remplace la prévisualisation par une vraie commande annulable.
/// Chemins JSON (« /translation/0 ») des champs qui diffèrent entre `before` et `after`.
fn changed_fields(before: &Value, after: &Value, path: &str, into: &mut BTreeSet<String>) {
    let mut pairs: Vec<(String, &Value, &Value)> = Vec::new();
    match (before, after) {
        (Value::Object(b), Value::Object(a)) if b.len() == a.len() => {
            for (key, after) in a {
                let Some(before) = b.get(key) else {
                    into.insert(path.to_owned());
                    return;
                };
                let key = key.replace('~', "~0").replace('/', "~1");
                pairs.push((key, before, after));
            }
        }
        (Value::Array(b), Value::Array(a)) if b.len() == a.len() => {
            let items = b.iter().zip(a).enumerate();
            pairs.extend(items.map(|(i, (b, a))| (i.to_string(), b, a)));
        }
        _ if before != after => {
            into.insert(path.to_owned());
        }
        _ => {}
    }
    for (key, before, after) in pairs {
        changed_fields(before, after, &format!("{path}/{key}"), into);
    }
}

fn commit_component(
    state: &mut EditorState,
    id: EntityId,
    component: &str,
    before: &Value,
    touched: &BTreeSet<String>,
) {
    let Some(e) = state.entity(id) else { return };
    let Ok(Some(current)) = state.engine.registry.get(&state.engine.world, e, component) else {
        return;
    };
    // L'état d'avant le réglage : le jeu peut avoir changé les autres champs depuis.
    let mut original = current.clone();
    for path in touched {
        match (original.pointer_mut(path), before.pointer(path)) {
            (Some(field), Some(before)) => *field = before.clone(),
            _ => original = before.clone(),
        }
    }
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

/// Fichiers d'un projet, sans ce qui est caché (`.simpleengine`) ni les fiches `.semeta`.
pub(crate) fn list_files(root: &std::path::Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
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

    #[test]
    fn internal_files_are_not_listed() {
        let root = std::env::temp_dir().join(format!("se_liste_{}", std::process::id()));
        std::fs::create_dir_all(root.join(".simpleengine")).unwrap();
        for file in [".simpleengine/asset_hashes.json", "a.png", "a.png.semeta"] {
            std::fs::write(root.join(file), "{}").unwrap();
        }
        assert_eq!(list_files(&root), [root.join("a.png")]);
        let _ = std::fs::remove_dir_all(&root);
    }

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
