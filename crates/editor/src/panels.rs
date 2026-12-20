//! Interface de l'éditeur : barre de menus, barre d'outils, panneaux ancrables, paramètres.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Color32, CornerRadius, Margin, RichText, Sense, Stroke, Ui};
use egui_dock::{DockArea, DockState, NodeIndex, TabViewer};
use se_command::{Command, EntityId, existing_ids};
use se_ecs::Name;
use se_mcp::{Permission, client_config_snippet, generate_token};
use serde_json::{Value, json};

use crate::state::{EditorState, PlayMode, Severity};
use crate::theme::{self, color};
use crate::viewport::Viewport;

mod brain;
mod cine;
mod code;
mod collab;
mod deploy;
mod particles;
mod pixel;
pub use brain::BrainPanel;
pub use cine::CinePanel;
pub use collab::CollabWindow;
pub use deploy::DeployWindow;
pub use particles::ParticlesPanel;
mod reflection;
pub use code::{CodePanel, GitPanel, highlight};
pub use pixel::PixelPanel;
pub use reflection::{ReflectionPanel, load_flow};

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
    /// Cinématiques, mode photo, replays (`.secine`, `.sereplay`).
    Cinematic,
    /// Phase 44 : déroulé des scripts écrits par l'IA.
    Reflection,
    /// Phase 23 : réglage des émetteurs de particules.
    Particles,
    /// Phase 67 : mini IA (entraînement, courbe, vue fantôme).
    Brains,
    /// Éditeur de code Luau (phase 58).
    Code,
    /// Git intégré (phase 58).
    Git,
}

impl Tab {
    fn title(self) -> &'static str {
        match self {
            Self::Viewport => "Viewport",
            Self::Hierarchy => "Hiérarchie",
            Self::Inspector => "Inspecteur",
            Self::Console => "Console",
            Self::Journal => "Journal IA",
            Self::Assets => "Assets",
            Self::PixelArt => "Pixel art",
            Self::Cinematic => "Cinématique",
            Self::Reflection => "Réflexion IA",
            Self::Particles => "Particules",
            Self::Brains => "Mini IA",
            Self::Code => "Code",
            Self::Git => "Git",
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
        Tab::Brains,
        Tab::Code,
    ]);
    let surface = dock.main_surface_mut();
    let [center, _left] = surface.split_left(NodeIndex::root(), 0.2, vec![Tab::Hierarchy]);
    let [center, _right] = surface.split_right(center, 0.76, vec![Tab::Inspector]);
    surface.split_below(
        center,
        0.7,
        vec![Tab::Console, Tab::Journal, Tab::Assets, Tab::Git],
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
    id: Option<EntityId>,
    original: Option<Value>,
}

struct ViewportDrag {
    id: EntityId,
    original: Value,
    grab_offset: glam::Vec2,
}

/// État de l'interface (hors moteur).
pub struct EditorUi {
    /// Disposition des panneaux.
    pub dock: DockState<Tab>,
    /// Fenêtre Paramètres ouverte.
    pub show_settings: bool,
    hierarchy_filter: String,
    json_buffers: std::collections::HashMap<(u64, String), String>,
    /// Valeur d'origine de chaque éditeur JSON : tant que le texte n'a pas été
    /// modifié, il suit la valeur vivante (utile pendant la lecture).
    json_bases: std::collections::HashMap<(u64, String), String>,
    transform_drag: TransformDrag,
    viewport_drag: Option<ViewportDrag>,
    panning: bool,
    assets_cache: Vec<PathBuf>,
    assets_refreshed: Option<Instant>,
    copied: Option<(String, Instant)>,
    journal_view_commands: bool,
    /// Taille voulue du viewport en pixels physiques (pour le prochain rendu).
    pub viewport_pixels: (u32, u32),
    /// Le viewport a le focus clavier du jeu (survolé pendant la lecture).
    pub game_focus: bool,
    fps: f32,
    frame_times: std::collections::VecDeque<Instant>,
    want_frame_all: bool,
    /// Panneau pixel art.
    pub pixel: PixelPanel,
    /// Fenêtre Déploiement (phase 40).
    pub deploy: DeployWindow,
    /// Panneau cinématique.
    pub cine: CinePanel,
    /// Panneau « Réflexion IA » (phase 44).
    pub reflection: ReflectionPanel,
    /// Panneau « Particules » (phase 23).
    pub particles: ParticlesPanel,
    /// Panneau « Mini IA » (phase 67).
    pub brain: BrainPanel,
    /// Panneau Code (Luau).
    pub code: CodePanel,
    /// Panneau Git.
    pub git: GitPanel,
    /// Fenêtre Collaboration (phase 58).
    pub collab: CollabWindow,
}

impl Default for EditorUi {
    fn default() -> Self {
        Self {
            dock: default_layout(),
            show_settings: false,
            hierarchy_filter: String::new(),
            json_buffers: std::collections::HashMap::new(),
            json_bases: std::collections::HashMap::new(),
            transform_drag: TransformDrag::default(),
            viewport_drag: None,
            panning: false,
            assets_cache: Vec::new(),
            assets_refreshed: None,
            copied: None,
            journal_view_commands: false,
            viewport_pixels: (960, 540),
            game_focus: false,
            fps: 0.0,
            frame_times: std::collections::VecDeque::new(),
            want_frame_all: true,
            pixel: PixelPanel::default(),
            deploy: DeployWindow::default(),
            cine: CinePanel::default(),
            reflection: ReflectionPanel::default(),
            particles: ParticlesPanel::default(),
            brain: BrainPanel::default(),
            code: CodePanel::default(),
            git: GitPanel::default(),
            collab: CollabWindow::default(),
        }
    }
}

fn entity_name(state: &mut EditorState, id: EntityId) -> String {
    state
        .entity(id)
        .and_then(|e| state.engine.world.get::<Name>(e).map(|n| n.0.clone()))
        .unwrap_or_default()
}

fn default_component(name: &str) -> Value {
    match name {
        "Name" => json!("entité"),
        "Transform" => json!({"translation": [0, 0]}),
        "Sprite" => json!({"image": client::view::BUILTIN_WHITE}),
        "Script" => json!({"path": "nouveau.luau"}),
        _ => json!({}),
    }
}

impl EditorUi {
    /// Dessine toute l'interface pour une image.
    pub fn show(&mut self, ui: &mut Ui, state: &mut EditorState, viewport: &mut Viewport) {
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
        if self.show_settings {
            self.settings_window(ui.ctx(), state);
        }
        self.deploy.show(ui.ctx(), state);
        self.collab.show(ui.ctx(), state);
    }

    fn shortcuts(&mut self, ui: &mut Ui, state: &mut EditorState, viewport: &mut Viewport) {
        let typing = ui.ctx().memory(|m| m.focused().is_some());
        if typing {
            return;
        }
        let (undo, redo, save, delete, frame, play) = ui.input(|i| {
            let cmd = i.modifiers.command;
            (
                cmd && !i.modifiers.shift && i.key_pressed(egui::Key::Z),
                cmd && (i.key_pressed(egui::Key::Y)
                    || (i.modifiers.shift && i.key_pressed(egui::Key::Z))),
                cmd && i.key_pressed(egui::Key::S),
                i.key_pressed(egui::Key::Delete),
                !cmd && i.key_pressed(egui::Key::F),
                i.key_pressed(egui::Key::F5),
            )
        });
        if state.mode() == PlayMode::Playing && self.game_focus {
            // Les touches vont au jeu, sauf F5 (arrêt).
            if play {
                state.stop();
            }
            return;
        }
        if undo {
            state.undo();
        }
        if redo {
            state.redo();
        }
        if save {
            state.save_scene();
        }
        if delete {
            state.delete_selected();
        }
        if frame {
            self.want_frame_all = true;
        }
        if play {
            state.play();
        }
        let _ = viewport;
    }

    fn menubar(&mut self, ui: &mut Ui, state: &mut EditorState, viewport: &mut Viewport) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.label(RichText::new("SimpleEngine").color(color::ACCENT).strong());
            ui.add_space(8.0);
            ui.menu_button("Fichier", |ui| {
                if ui.button("Nouvelle scène").clicked() {
                    state.stop();
                    let path = state.assets_root.join("scenes/empty.sescene");
                    if path.exists() {
                        state.open_scene(&path);
                    }
                    state.scene_path = None;
                    ui.close();
                }
                if ui.button("Enregistrer          Ctrl+S").clicked() {
                    state.save_scene();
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
            ui.menu_button("Paramètres", |ui| {
                if ui.button("IA (MCP)…").clicked() {
                    self.show_settings = true;
                    ui.close();
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (text, dot) = match (&state.mcp, &state.mcp_error) {
                    (Some(_), _) => (
                        format!("MCP actif · port {}", state.mcp_config.port),
                        color::OK,
                    ),
                    (None, Some(_)) => ("MCP en erreur".to_owned(), color::ERROR),
                    (None, None) => ("MCP arrêté".to_owned(), color::MUTED),
                };
                if theme::pill(ui, &text, dot)
                    .interact(Sense::click())
                    .on_hover_text("Paramètres > IA")
                    .clicked()
                {
                    self.show_settings = true;
                }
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
            if ui
                .add_enabled(state.history.undo_len() > 0, egui::Button::new("Annuler"))
                .on_hover_text(undo_hint)
                .clicked()
            {
                state.undo();
            }
            if ui
                .add_enabled(state.history.redo_len() > 0, egui::Button::new("Rétablir"))
                .on_hover_text("Rétablir")
                .clicked()
            {
                state.redo();
            }
            let mode = state.mode();
            let width = ui.available_width();
            ui.add_space((width / 2.0 - 170.0).max(0.0));
            let play_label = if mode == PlayMode::Playing {
                "En cours…"
            } else {
                "Play"
            };
            if mode == PlayMode::Playing {
                theme::accent_button(ui, play_label);
            } else if theme::accent_button(ui, play_label)
                .on_hover_text("F5")
                .clicked()
            {
                state.play();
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
            if ui
                .add_enabled(mode != PlayMode::Edit, egui::Button::new("Stop"))
                .on_hover_text("Arrête et restaure la scène d'avant Play")
                .clicked()
            {
                state.stop();
            }
            ui.separator();
            let building = state.build_running();
            if ui
                .add_enabled(
                    !building,
                    egui::Button::new(if building { "Build…" } else { "Build" }),
                )
                .on_hover_text(
                    "Build de distribution (runtime sans éditeur ni MCP + data.sepak) \
                     dans dist/ ; le résultat s'affiche dans la console",
                )
                .clicked()
            {
                state.build();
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
        });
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
            let count = existing_ids(&mut state.engine.world).len();
            ui.label(mono(format!("{count} entités")));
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
        match tab {
            Tab::Viewport => self.viewport_ui(ui),
            Tab::Hierarchy => self.hierarchy_ui(ui),
            Tab::Inspector => self.inspector_ui(ui),
            Tab::Console => self.console_ui(ui),
            Tab::Journal => self.journal_ui(ui),
            Tab::Assets => self.assets_ui(ui),
            Tab::PixelArt => self.pixel_ui(ui),
            Tab::Cinematic => self.cine_ui(ui),
            Tab::Reflection => self.reflection_ui(ui),
            Tab::Particles => self.particles_ui(ui),
            Tab::Brains => self.brain_ui(ui),
            Tab::Code => self.code_ui(ui),
            Tab::Git => self.git_ui(ui),
        }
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
        if self.ui_state.want_frame_all && !self.viewport.last_sprites.is_empty() {
            self.viewport
                .frame_all(rect.width() / rect.height().max(1.0));
            self.ui_state.want_frame_all = false;
        }
        let playing = self.state.mode() == PlayMode::Playing;
        self.ui_state.game_focus = playing && response.hovered();

        // Zoom (molette) autour du curseur, déplacement (clic droit / milieu).
        if response.hovered() {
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

        // Sélection et déplacement (édition seulement).
        if !playing {
            if response.drag_started_by(egui::PointerButton::Primary)
                && let Some(pos) = response.interact_pointer_pos()
            {
                let world = self.viewport.screen_to_world(rect, pos);
                if let Some(id) = self.viewport.pick(world) {
                    self.state.selected = Some(id);
                    if let Some(e) = self.state.entity(id)
                        && let Ok(Some(original)) =
                            self.state
                                .engine
                                .registry
                                .get(&self.state.engine.world, e, "Transform")
                    {
                        let t = self
                            .state
                            .engine
                            .world
                            .get::<se_ecs::Transform>(e)
                            .copied()
                            .unwrap_or_default();
                        self.ui_state.viewport_drag = Some(ViewportDrag {
                            id,
                            original,
                            grab_offset: t.translation - world,
                        });
                    }
                }
            }
            if let Some(drag) = &self.ui_state.viewport_drag
                && let Some(pos) = response.interact_pointer_pos()
                && response.dragged_by(egui::PointerButton::Primary)
            {
                let world = self.viewport.screen_to_world(rect, pos);
                let id = drag.id;
                let target = world + drag.grab_offset;
                if let Some(e) = self.state.entity(id)
                    && let Some(mut t) = self.state.engine.world.get_mut::<se_ecs::Transform>(e)
                {
                    t.translation = target;
                }
            }
            if response.drag_stopped()
                && let Some(drag) = self.ui_state.viewport_drag.take()
            {
                commit_transform(self.state, drag.id, drag.original);
            }
            if response.clicked()
                && let Some(pos) = response.interact_pointer_pos()
            {
                let world = self.viewport.screen_to_world(rect, pos);
                self.state.selected = self.viewport.pick(world);
            }
        }

        // Contour de la sélection.
        if let Some(sel) = self.state.selected
            && let Some((_, s)) = self.viewport.last_sprites.iter().find(|(id, _)| *id == sel)
        {
            let half = s.size.abs() * 0.5;
            let (sin, cos) = s.rotation.sin_cos();
            let corners: Vec<egui::Pos2> = [
                (-1.0, -1.0),
                (1.0, -1.0),
                (1.0, 1.0),
                (-1.0, 1.0),
                (-1.0, -1.0),
            ]
            .iter()
            .map(|(x, y)| {
                let local = glam::Vec2::new(x * half.x, y * half.y);
                let w = s.position
                    + glam::Vec2::new(local.x * cos - local.y * sin, local.x * sin + local.y * cos);
                self.viewport.world_to_screen(rect, w)
            })
            .collect();
            painter.add(egui::Shape::line(corners, Stroke::new(1.5, color::ACCENT)));
        }

        // Pastille de mode en haut à gauche.
        let label = match self.state.mode() {
            PlayMode::Edit => "Édition",
            PlayMode::Playing => "● Lecture",
            PlayMode::Paused => "Pause",
        };
        let text_color = if playing { color::ACCENT } else { color::MUTED };
        painter.text(
            rect.left_top() + egui::vec2(10.0, 8.0),
            egui::Align2::LEFT_TOP,
            label,
            egui::FontId::proportional(12.0),
            text_color,
        );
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

    fn hierarchy_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui.button("+ Entité").clicked() {
                let at = self.viewport.camera.position;
                self.state.create_entity("entité", [at.x, at.y]);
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
        let filter = self.ui_state.hierarchy_filter.to_lowercase();
        let ids = existing_ids(&mut self.state.engine.world);
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                for id in ids {
                    let name = entity_name(self.state, id);
                    if !filter.is_empty() && !name.to_lowercase().contains(&filter) {
                        continue;
                    }
                    let selected = self.state.selected == Some(id);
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
                    let r = ui.add(
                        egui::Button::selectable(selected, RichText::new(label))
                            .right_text(right)
                            .min_size(egui::vec2(ui.available_width(), 22.0)),
                    );
                    if r.clicked() {
                        self.state.selected = Some(id);
                    }
                }
            });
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

        let mut remove = None;
        for (name, value) in &components {
            if name == "Name" {
                continue;
            }
            ui.add_space(6.0);
            egui::Frame::new()
                .fill(color::PANEL_HEADER)
                .corner_radius(CornerRadius::same(theme::CONTROL_RADIUS))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        theme::section(ui, name);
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
                    } else {
                        self.json_editor(ui, id, name, value);
                    }
                });
        }
        if let Some(name) = remove {
            self.state.execute(Command::RemoveComponent { id, name });
        }

        ui.add_space(8.0);
        let missing: Vec<&str> = self
            .state
            .engine
            .registry
            .names()
            .into_iter()
            .filter(|n| !components.contains_key(*n))
            .collect();
        if !missing.is_empty() {
            ui.menu_button("+ Ajouter un composant", |ui| {
                for name in missing {
                    if ui.button(name).clicked() {
                        self.state.execute(Command::SetComponent {
                            id,
                            name: name.to_owned(),
                            value: default_component(name),
                        });
                        ui.close();
                    }
                }
            });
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
                ui.label("Position");
                responses.push(
                    ui.add(
                        egui::DragValue::new(&mut t.translation.x)
                            .speed(0.05)
                            .prefix("x "),
                    ),
                );
                responses.push(
                    ui.add(
                        egui::DragValue::new(&mut t.translation.y)
                            .speed(0.05)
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
                            .prefix("x "),
                    ),
                );
                responses.push(
                    ui.add(
                        egui::DragValue::new(&mut t.scale.y)
                            .speed(0.02)
                            .prefix("y "),
                    ),
                );
                ui.end_row();
            });
        let started = responses
            .iter()
            .any(|r| r.drag_started() || r.gained_focus());
        let ended = responses.iter().any(|r| r.drag_stopped() || r.lost_focus());
        let drag = &mut self.ui_state.transform_drag;
        if (started || (t != before && drag.id != Some(id)))
            && drag.id != Some(id)
            && let Ok(original) = serde_json::to_value(before)
        {
            drag.id = Some(id);
            drag.original = Some(original);
        }
        if t != before
            && let Some(mut live) = self.state.engine.world.get_mut::<se_ecs::Transform>(entity)
        {
            // Aperçu en direct ; la commande annulable est créée au relâchement.
            *live = t;
        }
        let dragging = responses.iter().any(egui::Response::dragged);
        let focused = responses.iter().any(egui::Response::has_focus);
        if (ended || (!dragging && !focused))
            && drag.id == Some(id)
            && let Some(original) = drag.original.take()
        {
            drag.id = None;
            commit_transform(self.state, id, original);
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
                        self.state.execute(Command::SetComponent {
                            id,
                            name: name.to_owned(),
                            value,
                        });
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

    fn assets_ui(&mut self, ui: &mut Ui) {
        let stale = self
            .ui_state
            .assets_refreshed
            .is_none_or(|t| t.elapsed() > Duration::from_secs(2));
        if stale {
            self.ui_state.assets_cache = list_files(&self.state.assets_root);
            self.ui_state.assets_refreshed = Some(Instant::now());
        }
        ui.label(
            RichText::new(self.state.assets_root.display().to_string())
                .monospace()
                .color(color::MUTED)
                .small(),
        );
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                for path in self.ui_state.assets_cache.clone() {
                    let rel = path
                        .strip_prefix(&self.state.assets_root)
                        .map(|p| p.display().to_string())
                        .unwrap_or_default();
                    let icon = match path.extension().and_then(|e| e.to_str()) {
                        Some("sescene") => "scène ",
                        Some("luau") => "script",
                        Some("png") => "image ",
                        Some("sesprite") => "pixel ",
                        Some("ogg") => "son   ",
                        _ => "      ",
                    };
                    let r = ui
                        .horizontal(|ui| {
                            ui.label(RichText::new(icon).monospace().color(color::MUTED).small());
                            ui.add(
                                egui::Label::new(RichText::new(&rel).monospace())
                                    .sense(Sense::click()),
                            )
                        })
                        .inner;
                    let r = r.on_hover_text(if rel.ends_with(".sescene") {
                        "Double-clic : ouvrir la scène"
                    } else if rel.ends_with(".sesprite") {
                        "Double-clic : ouvrir dans le panneau Pixel art"
                    } else {
                        "Chemin à utiliser dans les composants"
                    });
                    if r.double_clicked() && rel.ends_with(".sesprite") {
                        let rel = rel.replace('\\', "/");
                        self.pixel_open(&rel);
                        self.ui_state.pixel.focus_tab = true;
                    }
                    if r.double_clicked() && rel.ends_with(".sescene") {
                        self.state.open_scene(&path);
                        self.ui_state.want_frame_all = true;
                    }
                    if r.clicked() {
                        ui.ctx().copy_text(rel.replace('\\', "/"));
                    }
                }
            });
    }
}

/// Remplace la prévisualisation par une vraie commande annulable.
fn commit_transform(state: &mut EditorState, id: EntityId, original: Value) {
    let Some(e) = state.entity(id) else { return };
    let Ok(Some(current)) = state
        .engine
        .registry
        .get(&state.engine.world, e, "Transform")
    else {
        return;
    };
    if current == original {
        return;
    }
    // Remet l'original pour que l'inverse de la commande le restaure.
    let mut entity = state.engine.world.entity_mut(e);
    let _ = state
        .engine
        .registry
        .insert(&mut entity, "Transform", original);
    state.execute(Command::SetComponent {
        id,
        name: "Transform".into(),
        value: current,
    });
}

fn list_files(root: &std::path::Path) -> Vec<PathBuf> {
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
            } else {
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
