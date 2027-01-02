//! Binaire de l'éditeur SimpleEngine.
//!
//! ```text
//! cargo run -p editor [-- [--project] DOSSIER|FICHIER.seproj] [--scene FICHIER.sescene] [--seconds N] [--detach PANNEAU]
//! ```
//!
//! `--detach PANNEAU` (répétable) : ouvre ce panneau dans sa propre fenêtre dès le départ
//! (ex. `--detach Inspecteur`), sur un autre écran s'il y en a plusieurs.
//!
//! `--modkit DOSSIER` : ouvre un jeu compilé à travers son kit de mod (`game/modkit`).
//! Sans projet ni scène : écran d'accueil (nouveau projet, projets récents, exemples), aussi
//! affiché par `--new-project`.
//! `--project` : dossier du projet ou son `.seproj`, dont la scène de départ est ouverte. Un
//! dossier sans `.seproj` marche aussi (ses assets sont dans `DOSSIER/assets`, sinon
//! `DOSSIER`).
//! La configuration MCP est celle de la personne, dans `se_starter::data_dir()/mcp.toml`
//! (créée au besoin, jeton aléatoire) : la même par l'accueil, un double-clic sur un `.seproj`
//! ou `--project`, sinon une IA déjà branchée serait refusée. `--mcp-config FICHIER` en
//! désigne une autre. Le serveur démarre si elle l'active.
//! `--mcp-lien CLIENT` : pas de fenêtre ; relie un logiciel d'IA à l'éditeur ouvert, par l'entrée
//! et la sortie standard (`se_mcp::link`, menu Aide > Brancher une IA). Avec `--mcp-dossier D`
//! (dossier de liaison) et `--mcp-tous-les-outils`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use client::window_rest::WindowRest;
use editor::asset_watch::AssetWatch;
use editor::gfx::{Gfx, WindowGfx};
use editor::panels::{EditorUi, Tab, WindowRequest};
use editor::play_place::{GameWindow, PlayPlace};
use editor::project::OpenProject;
use editor::state::{EditorState, PlayMode};
use editor::viewport::Viewport;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

struct Options {
    project: Option<PathBuf>,
    new_project: bool,
    scene: Option<PathBuf>,
    seconds: Option<f64>,
    detach: Vec<Tab>,
    mcp_config: Option<PathBuf>,
}

impl Options {
    fn parse() -> Result<Self> {
        let mut options = Self {
            project: None,
            new_project: false,
            scene: None,
            seconds: None,
            detach: Vec::new(),
            mcp_config: None,
        };
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--project" => {
                    let v = args
                        .next()
                        .context("--project attend un dossier ou un fichier .seproj")?;
                    options.project = Some(v.into());
                }
                "--mcp-config" => {
                    let v = args.next().context("--mcp-config attend un fichier")?;
                    options.mcp_config = Some(v.into());
                }
                "--new-project" => options.new_project = true,
                // Phase 86 : ouvre le jeu à travers son kit de mod (seulement ce qui est ouvert).
                "--modkit" => {
                    let kit: PathBuf = args
                        .next()
                        .context("--modkit attend le dossier du kit")?
                        .into();
                    let manifest = se_build::ModKitManifest::load(&kit)?;
                    println!(
                        "kit de mod de « {} » {} (jeu « {} ») : seuls les éléments ouverts aux mods sont visibles",
                        manifest.game, manifest.game_version, manifest.game_id
                    );
                    options.project = Some(kit);
                }
                "--scene" => {
                    options.scene = Some(args.next().context("--scene attend un fichier")?.into())
                }
                "--seconds" => {
                    let v = args.next().context("--seconds attend un nombre")?;
                    options.seconds = Some(
                        v.parse()
                            .map_err(|_| anyhow::anyhow!("--seconds : « {v} » invalide"))?,
                    );
                }
                "--detach" => {
                    let v = args.next().context("--detach attend un nom de panneau")?;
                    let tab = Tab::from_title(&v).with_context(|| {
                        format!(
                            "--detach : panneau « {v} » inconnu ; panneaux : {}",
                            Tab::ALL.map(Tab::title).join(", ")
                        )
                    })?;
                    options.detach.push(tab);
                }
                // Fichier double-cliqué ou glissé sur l'éditeur.
                other if !other.starts_with('-') && Path::new(other).exists() => {
                    options.project = Some(other.into());
                }
                other => {
                    bail!(
                        "option « {other} » inconnue ; options : --project, --new-project, --modkit, --scene, --seconds, --detach, --mcp-config"
                    )
                }
            }
        }
        Ok(options)
    }
}

/// Mise à jour lancée par un hub trop ancien pour se remplacer lui-même : l'éditeur le fait.
fn refresh_hub() {
    let root = std::env::current_exe()
        .ok()
        .and_then(|exe| se_starter::installation_of(&exe));
    if let Some(root) = root {
        match se_starter::refresh_hub(&root) {
            Ok(true) => println!("SimpleEngine Setup mis à jour"),
            Ok(false) => {}
            Err(e) => eprintln!("SimpleEngine Setup garde son ancienne version : {e}"),
        }
        // L'ancien hub a laissé deux raccourcis : le nouveau n'en garde qu'un, vers l'accueil.
        if se_starter::has_old_shortcuts(&root) {
            let hub = root.join(se_starter::INSTALLED_HUB);
            if let Err(e) = std::process::Command::new(&hub)
                .arg(se_starter::ONE_SHORTCUT_ARG)
                .spawn()
            {
                eprintln!("{} ne démarre pas : {e}", hub.display());
            }
        }
    }
}

/// Dossier d'assets d'un projet sans `.seproj`.
fn assets_of(project: &Path) -> PathBuf {
    let assets = project.join("assets");
    if assets.is_dir() {
        assets
    } else {
        project.to_path_buf()
    }
}

/// État de départ : projet, simple dossier, ou écran d'accueil (deuxième valeur). `data` :
/// dossier des réglages de la personne (`se_starter::data_dir()`).
fn open_state(options: &Options, data: &Path) -> Result<(EditorState, bool)> {
    let mcp_config = options
        .mcp_config
        .clone()
        .unwrap_or_else(|| data.join("mcp.toml"));
    // `--scene` seul : le dossier courant est le projet, comme avant.
    let path = match (&options.project, &options.scene) {
        (Some(path), _) => path.clone(),
        (None, Some(_)) => PathBuf::from("."),
        (None, None) => {
            let assets = data.join("brouillon/assets");
            std::fs::create_dir_all(&assets)
                .with_context(|| format!("dossier « {} » impossible à créer", assets.display()))?;
            return Ok((EditorState::new(assets, mcp_config)?, true));
        }
    };
    let is_file = path.is_file();
    let project = match OpenProject::load(&path) {
        Ok(project) => Some(project),
        // Dossier de travail sans `.seproj` : accepté, un fichier illisible non.
        Err(_) if !is_file && se_starter::project_file_in(&path).is_err() => None,
        Err(e) => bail!(e),
    };
    let dir = project.as_ref().map_or(path, |p| p.dir.clone());
    let assets = project
        .as_ref()
        .map_or_else(|| assets_of(&dir), OpenProject::assets);
    let of_project = dir.join(".simpleengine/mcp.toml");
    if options.mcp_config.is_none() && of_project.is_file() {
        println!(
            "MCP : « {} » n'est plus lu, tous les projets partagent « {} » ; --mcp-config pour le reprendre",
            of_project.display(),
            mcp_config.display()
        );
    }
    let mut state = EditorState::new(assets, mcp_config)?;
    println!(
        "{} {} — éditeur, projet « {} »",
        se_core::ENGINE_NAME,
        se_core::ENGINE_VERSION,
        dir.display()
    );
    if let Some(project) = project {
        state.set_project(project);
    } else if options.scene.is_none() {
        // `empty.sescene` sert de modèle : l'ouvrir ferait enregistrer le travail dedans.
        state.start_untitled();
    }
    if let Some(scene) = &options.scene {
        state.open_scene(scene);
    }
    Ok((state, options.new_project))
}

/// Panneau détaché dans sa propre fenêtre du système.
struct Detached {
    tab: Tab,
    gfx: WindowGfx,
    /// Texture du viewport enregistrée dans le rendu egui de cette fenêtre, et sa génération.
    viewport_texture: Option<(egui::TextureId, u64)>,
}

/// Temps entre deux dessins quand personne ne voit l'éditeur.
const HIDDEN_IMAGE: Duration = Duration::from_secs(1);

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Images de l'éditeur depuis son ouverture.
static FRAMES: AtomicU32 = AtomicU32::new(0);

struct App {
    options: Options,
    state: EditorState,
    ui: EditorUi,
    /// Projet pour lequel le viewport a été créé.
    project_generation: u64,
    gfx: Option<Gfx>,
    viewport: Option<Viewport>,
    detached: Vec<Detached>,
    /// Fenêtre où la souris est cachée et gardée pour le jeu.
    mouse_window: Option<WindowId>,
    /// Majuscule, Ctrl et Alt enfoncées.
    modifiers: winit::keyboard::ModifiersState,
    last: Instant,
    /// Aucune fenêtre de l'éditeur ne se voit : il continue sans occuper la machine.
    rest: WindowRest,
    /// Dernier dessin de la vue et de l'interface.
    drawn: Instant,
    started: Instant,
    /// Première image affichée : l'accueil peut se fermer.
    shown: bool,
    error: Option<anyhow::Error>,
    /// Fichiers déplacés ou modifiés hors de l'éditeur (phase 133).
    assets: AssetWatch,
    /// Boîte noire (phase 228).
    recorder: se_debug::BlackBox,
    feed: client::blackbox::Feed,
}

impl App {
    fn init(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let window = Arc::new(
            event_loop
                .create_window(
                    se_render::with_app_icon(Window::default_attributes())
                        .with_title(format!("{} — éditeur", se_core::ENGINE_NAME))
                        .with_inner_size(LogicalSize::new(1440.0, 860.0))
                        .with_visible(false),
                )
                .context("création de la fenêtre impossible")?,
        );
        let mut gfx = Gfx::new(window)?;
        gfx.main.attach_reader(event_loop);
        println!("GPU : {}", gfx.gpu.adapter_summary());
        se_debug::crash::set_gpu(&gfx.gpu.adapter_name());
        if let Some(reports) = &mut self.state.reports {
            let size = gfx.main.window.inner_size();
            let gpu = gfx.gpu.adapter_name();
            reports.link().set_machine(&gpu, [size.width, size.height]);
        }
        for tab in std::mem::take(&mut self.options.detach) {
            self.ui.detach(tab);
        }
        let mut viewport = Viewport::new(&gfx.gpu, &self.state.assets_root).beside_window();
        let bg = editor::theme::color::viewport();
        let lin = |c: u8| {
            let c = f64::from(c) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        viewport_set_clear(&mut viewport, [lin(bg.r()), lin(bg.g()), lin(bg.b()), 1.0]);
        client::blackbox::watch_gpu(&self.recorder, &gfx.gpu);
        self.recorder.start(None);
        self.viewport = Some(viewport);
        self.gfx = Some(gfx);
        self.last = Instant::now();
        self.started = Instant::now();
        Ok(())
    }

    /// Recrée le rendu de toutes les fenêtres après une perte du GPU (phase 120).
    fn recover_gpu(&mut self, reason: &str) -> Result<()> {
        // Par précaution : si le GPU ne revient pas, rien n'est perdu.
        if self.state.has_unsaved_changes() {
            self.state.autosave_now();
        }
        self.state.used("carte graphique perdue");
        let started = Instant::now();
        let Some(lost) = self.gfx.take() else {
            return Ok(());
        };
        self.recorder.forget_gpu();
        let main = lost.main.keep();
        let detached: Vec<_> = self
            .detached
            .drain(..)
            .map(|d| (d.tab, d.gfx.keep()))
            .collect();
        let gfx = Gfx::reopen(main)?;
        for (tab, kept) in detached {
            self.detached.push(Detached {
                tab,
                gfx: gfx.reopen_window(kept)?,
                viewport_texture: None,
            });
        }
        if let Some(viewport) = &mut self.viewport {
            viewport.gpu_restored(&gfx.gpu);
        }
        self.state.shots.gpu_lost();
        client::blackbox::watch_gpu(&self.recorder, &gfx.gpu);
        self.gfx = Some(gfx);
        let seconds = started.elapsed().as_secs_f32();
        let world = &mut self.state.engine.world;
        world.remove_resource::<se_ecs::GpuCapabilities>();
        let mut recoveries = world.get_resource_or_insert_with(se_ecs::GpuRecoveries::default);
        recoveries.count += 1;
        recoveries.last_seconds = seconds;
        recoveries.last_reason = reason.to_owned();
        recoveries.last_steps.clear();
        self.state.say(
            editor::state::Severity::Warn,
            format!("{reason} ; rendu relancé en {seconds:.1} s, rien n'est perdu"),
        );
        Ok(())
    }

    /// Ouvre une fenêtre pour chaque panneau détaché qui n'en a pas, ferme les autres.
    fn sync_windows(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(d) = self.detached.iter().find(|d| d.tab == Tab::Game)
            && !self.ui.os_windows.contains(&Tab::Game)
        {
            let place = window_place(&d.gfx.window, self.ui.prefs.game_window);
            self.ui.keep_game_window(place, &mut self.state);
        }
        self.detached
            .retain(|d| self.ui.os_windows.contains(&d.tab));
        let Some(gfx) = &mut self.gfx else { return };
        // Deux fenêtres qui attendent chacune leur écran se ralentiraient l'une l'autre : le jeu
        // seul donne le rythme. Réduit, il n'en donne plus : l'éditeur tournerait à vide, à fond.
        let game = (self.detached.iter())
            .any(|d| d.tab == Tab::Game && d.gfx.window.is_minimized() != Some(true));
        gfx.main.set_vsync(&gfx.gpu, !game);
        let missing: Vec<Tab> = self
            .ui
            .os_windows
            .iter()
            .copied()
            .filter(|t| !self.detached.iter().any(|d| d.tab == *t))
            .collect();
        for tab in missing {
            let opened = if tab == Tab::Game {
                let asked = self.ui.game_mouse.asked();
                open_game(event_loop, gfx, self.ui.prefs.game_window, asked)
            } else {
                open_detached(event_loop, gfx, tab, self.detached.len())
            };
            match opened {
                Ok(d) => self.detached.push(d),
                Err(e) => {
                    if tab == Tab::Game {
                        // La partie continue, dans l'éditeur.
                        self.state.set_play_place(PlayPlace::Beside);
                    } else {
                        self.ui.attach(tab);
                    }
                    self.state.say(
                        editor::state::Severity::Error,
                        format!("fenêtre du panneau « {} » impossible : {e:#}", tab.title()),
                    );
                }
            }
        }
    }

    /// Dessine chaque panneau détaché dans sa fenêtre.
    fn draw_detached(&mut self) {
        let (Some(gfx), Some(viewport)) = (&mut self.gfx, &mut self.viewport) else {
            return;
        };
        for d in &mut self.detached {
            // Le viewport est une texture du GPU partagé : chaque fenêtre l'enregistre dans
            // son propre rendu egui, et la réenregistre quand elle est recréée.
            let mut swapped = None;
            let shown = match d.tab {
                Tab::Viewport => Some(&mut *viewport),
                Tab::Game => viewport.game.as_deref_mut(),
                _ => None,
            };
            if let Some(shown) = shown
                && let Some(view) = shown.egui_view()
            {
                let generation = shown.generation;
                let id = match d.viewport_texture {
                    Some((id, g)) if g == generation => id,
                    Some((id, _)) => {
                        d.gfx.renderer.update_egui_texture_from_wgpu_texture(
                            &gfx.gpu.device,
                            view,
                            wgpu::FilterMode::Nearest,
                            id,
                        );
                        id
                    }
                    None => d.gfx.renderer.register_native_texture(
                        &gfx.gpu.device,
                        view,
                        wgpu::FilterMode::Nearest,
                    ),
                };
                d.viewport_texture = Some((id, generation));
                swapped = Some(shown.texture_id.replace(id));
            }
            let input = d.gfx.take_input();
            let ui_state = &mut self.ui;
            let state = &mut self.state;
            let tab = d.tab;
            let output = d.gfx.egui.run_ui(input, |ui| {
                ui_state.show_window(ui, state, viewport, tab);
            });
            if let Some(main_id) = swapped {
                match (d.tab, &mut viewport.game) {
                    (Tab::Game, Some(game)) => game.texture_id = main_id,
                    _ => viewport.texture_id = main_id,
                }
            }
            let shots = (d.tab == Tab::Viewport).then_some(&mut self.state.shots);
            d.gfx.paint(&gfx.gpu, output, shots);
        }
    }

    /// Applique les demandes de l'interface (écran suivant, premier plan).
    fn handle_window_requests(&mut self) {
        let Some(gfx) = &self.gfx else { return };
        for request in std::mem::take(&mut self.ui.window_requests) {
            match request {
                WindowRequest::MoveToScreen { tab, step } => {
                    let window = match tab {
                        None => Some(&gfx.main.window),
                        Some(t) => self
                            .detached
                            .iter()
                            .find(|d| d.tab == t)
                            .map(|d| &d.gfx.window),
                    };
                    if let Some(window) = window {
                        let name = move_to_screen(window, step);
                        self.state.say(editor::state::Severity::Info, name);
                    }
                }
                WindowRequest::Focus(t) => {
                    if let Some(d) = self.detached.iter().find(|d| d.tab == t) {
                        d.gfx.window.focus_window();
                    }
                }
            }
        }
    }

    /// Clavier : va au jeu pendant la lecture quand la souris est sur le viewport.
    /// `window` : fenêtre qui reçoit la touche.
    fn key_event(
        &mut self,
        key: &winit::event::KeyEvent,
        wants_keyboard: bool,
        window: Option<Tab>,
    ) {
        let pressed = key.state == ElementState::Pressed;
        let playing = self.state.mode() == PlayMode::Playing;
        let captured = self.ui.game_mouse.captured();
        let typing = wants_keyboard && !captured;
        if playing && pressed && !typing {
            let free = self.modifiers.shift_key()
                && key.physical_key == PhysicalKey::Code(KeyCode::Backquote);
            // Échap rend aussi la souris, comme dans le jeu exporté, si le jeu ne s'en sert pas.
            let escape = captured
                && key.physical_key == PhysicalKey::Code(KeyCode::Escape)
                && !self.state.game_io.uses_key(key);
            if free || escape {
                if !key.repeat {
                    self.ui.game_mouse.toggle();
                    self.ui.game_focus = false;
                    self.release_game();
                    self.update_mouse();
                }
                return;
            }
        }
        if pressed && self.is_shot(key) {
            // Souris au jeu : l'interface n'a pas vu la touche.
            if captured && !key.repeat {
                self.ui.take_shot(&mut self.state);
            }
            return;
        }
        let to_game = playing && self.ui.game_focus && !typing && self.hosts_game(window);
        if to_game || !pressed {
            self.state.game_io.handle_key_event(key);
            if let Some(ui) = &mut self.state.game.ui {
                ui.handle_key_event(key);
            }
            client::keys::apply_event(&mut self.state.engine.world, key);
        }
    }

    /// Le raccourci des captures d'écran : il ne va pas au jeu.
    fn is_shot(&self, key: &winit::event::KeyEvent) -> bool {
        use winit::keyboard::Key;
        let name = match &key.logical_key {
            Key::Named(named) => format!("{named:?}"),
            Key::Character(text) => text.to_uppercase(),
            _ => return false,
        };
        let modifiers = egui::Modifiers {
            alt: self.modifiers.alt_key(),
            ctrl: self.modifiers.control_key(),
            shift: self.modifiers.shift_key(),
            mac_cmd: self.modifiers.super_key(),
            command: self.modifiers.control_key(),
        };
        egui::Key::from_name(&name).is_some_and(|key| self.ui.shot_shortcut().is(modifiers, key))
    }

    /// Le jeu s'affiche dans cette fenêtre (`None` : la principale).
    fn hosts_game(&mut self, window: Option<Tab>) -> bool {
        self.ui.game_window(&mut self.state) == window
    }

    /// Phase 131 : souris et molette vont au jeu pendant la lecture, sur le viewport.
    fn mouse_event(&mut self, event: &WindowEvent, window: Option<Tab>) {
        let to_game =
            self.state.mode() == PlayMode::Playing && self.ui.game_focus && self.hosts_game(window);
        match event {
            WindowEvent::MouseInput { state, button, .. }
                if to_game || *state == ElementState::Released =>
            {
                self.state.game_io.handle_mouse_button(*button, *state);
                if *state == ElementState::Pressed {
                    match button {
                        MouseButton::Left => self.ui.game_mouse.press("left"),
                        MouseButton::Right => self.ui.game_mouse.press("right"),
                        MouseButton::Middle => self.ui.game_mouse.press("middle"),
                        _ => {}
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } if to_game => {
                self.state.game_io.handle_scroll(*delta);
            }
            _ => {}
        }
    }

    /// Pendant que le jeu tient la souris, l'interface de l'éditeur ne voit ni ses mouvements ni
    /// les touches : un tir n'appuie pas sur un bouton caché derrière. F5 arrête toujours, et ce
    /// qui se relâche passe toujours. `true` : événement traité ici.
    fn for_game_only(&mut self, event: &WindowEvent, window: Option<Tab>) -> bool {
        if !self.hosts_game(window) || !self.ui.game_mouse.captured() {
            return false;
        }
        match event {
            // F5 gardée enfoncée depuis le lancement n'arrête pas l'essai.
            WindowEvent::KeyboardInput { event: key, .. }
                if key.state == ElementState::Pressed
                    && (key.repeat || key.physical_key != PhysicalKey::Code(KeyCode::F5)) =>
            {
                let key = key.clone();
                self.key_event(&key, false, window);
                true
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                ..
            }
            | WindowEvent::MouseWheel { .. } => {
                self.mouse_event(event, window);
                true
            }
            WindowEvent::CursorMoved { .. }
            | WindowEvent::CursorEntered { .. }
            | WindowEvent::CursorLeft { .. }
            | WindowEvent::Ime(_) => true,
            _ => false,
        }
    }

    /// Relâche toutes les touches et tous les boutons tenus dans le jeu.
    fn release_game(&mut self) {
        client::keys::release_all(&mut self.state.engine.world);
        self.state.game_io.release_all(&mut self.state.engine.world);
        if let Some(ui) = &mut self.state.game.ui {
            ui.release_all();
        }
    }

    /// Donne la souris au jeu qui vise avec elle, ou la rend à l'éditeur.
    fn update_mouse(&mut self) {
        let home = self.ui.game_window(&mut self.state);
        let Some(gfx) = &mut self.gfx else { return };
        let detached = self.detached.iter().position(|d| Some(d.tab) == home);
        let host = detached.map_or(&gfx.main, |i| &self.detached[i].gfx);
        let wanted = self.state.game_wants_mouse();
        let mouse = &mut self.ui.game_mouse;
        if mouse.take_window_call() && detached.is_some() {
            host.window.focus_window();
        }
        let running = self.state.mode() != PlayMode::Edit;
        mouse.update(running, wanted, host.window.has_focus());
        let target = mouse.captured().then(|| host.window.id());
        if target == self.mouse_window {
            return;
        }
        let mut result = Ok(());
        if self.mouse_window.is_some() {
            for window in std::iter::once(&gfx.main).chain(self.detached.iter().map(|d| &d.gfx)) {
                result = result.and(client::app::grab_mouse(&window.window, false));
            }
        }
        if target.is_some() {
            // Au milieu du jeu : un clic n'y touche ni la barre de titre ni une autre fenêtre.
            let center = self.ui.game_rect.center();
            let at = center * host.egui.pixels_per_point();
            // Refusé par certains systèmes : sans conséquence, la souris est gardée juste après.
            let _ = host
                .window
                .set_cursor_position(PhysicalPosition::new(f64::from(at.x), f64::from(at.y)));
            result = result.and(client::app::grab_mouse(&host.window, true));
            // L'interface l'y croit aussi : quand un menu du jeu s'ouvre, elle est sur la vue.
            let host = detached.map_or(&mut gfx.main, |i| &mut self.detached[i].gfx);
            let events = &mut host.egui_state.egui_input_mut().events;
            events.push(egui::Event::PointerMoved(center));
        }
        self.mouse_window = target;
        if let Err(e) = result {
            let text = format!("souris : {e}");
            self.state.say(editor::state::Severity::Warn, text);
        }
    }

    /// Événement d'une fenêtre de panneau détaché.
    fn detached_event(&mut self, index: usize, event: &WindowEvent) {
        let window = Some(self.detached[index].tab);
        if self.for_game_only(event, window) {
            return;
        }
        let home = self.ui.game_window(&mut self.state);
        let Some(gfx) = &self.gfx else { return };
        let d = &mut self.detached[index];
        // Rien à redemander : la fenêtre principale dessine aussi celle-ci, à chaque image. Sous
        // Windows, une fenêtre qui redemande son dessin en le recevant ne laisse plus son tour à
        // l'autre, et l'éditeur se fige.
        let _ = d.gfx.egui_state.on_window_event(&d.gfx.window, event);
        let wants_keyboard = d.gfx.egui.egui_wants_keyboard_input();
        match event {
            // Fermer la fenêtre du jeu arrête la partie, comme chez un joueur.
            WindowEvent::CloseRequested if d.tab == Tab::Game => self.state.stop(),
            // Fermer la fenêtre ramène le panneau dans l'éditeur.
            WindowEvent::CloseRequested => {
                let tab = d.tab;
                self.ui.attach(tab);
            }
            WindowEvent::Resized(size) => d.gfx.resize(&gfx.gpu, size.width, size.height),
            WindowEvent::KeyboardInput { event: key, .. }
                if d.tab == Tab::Game
                    && key.physical_key == PhysicalKey::Code(KeyCode::F11)
                    && key.state == ElementState::Pressed =>
            {
                if !key.repeat {
                    toggle_fullscreen(&d.gfx.window);
                }
            }
            WindowEvent::KeyboardInput { event: key, .. } => {
                let key = key.clone();
                self.key_event(&key, wants_keyboard, window);
            }
            WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } => {
                self.mouse_event(event, window);
            }
            WindowEvent::Focused(false) if Some(d.tab) == home => {
                self.ui.game_mouse.window_left();
                self.release_game();
            }
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            _ => {}
        }
    }

    /// Essai : fenêtre du jeu ouverte, réduite, rouverte ; images de l'éditeur par seconde à chaque étape.
    fn try_minimizing(&mut self, event_loop: &ActiveEventLoop) {
        static TRIAL: std::sync::Mutex<Option<(usize, bool, Instant, u32)>> =
            std::sync::Mutex::new(None);
        const STEPS: [(&str, bool); 3] =
            [("ouverte", false), ("reduite", true), ("rouverte", false)];
        let Some(game) = self.detached.iter().find(|d| d.tab == Tab::Game) else {
            // Une partie s'ouvre d'elle-même dans sa fenêtre.
            if FRAMES.load(Relaxed) > 5 && self.state.mode() == PlayMode::Edit {
                self.state
                    .set_play_place(editor::play_place::PlayPlace::Window);
                self.state.play();
            }
            return;
        };
        let (window, now) = (&game.gfx.window, Instant::now());
        let Ok(mut trial) = TRIAL.lock() else { return };
        let (step, counting, since, frames) =
            trial.get_or_insert((0, false, now, FRAMES.load(Relaxed)));
        let spent = (now - *since).as_secs_f64();
        let wait = if *step == 0 { 15.0 } else { 3.0 };
        if !*counting && spent > wait {
            (*counting, *since, *frames) = (true, now, FRAMES.load(Relaxed));
        } else if *counting && spent > 5.0 {
            let rate = f64::from(FRAMES.load(Relaxed) - *frames) / spent;
            println!(
                "fenetre {} : {rate:.1} images/s (réduite : {:?}, visible : {:?}, écran : {:?})",
                STEPS[*step].0,
                window.is_minimized(),
                window.is_visible(),
                window
                    .current_monitor()
                    .and_then(|m| m.refresh_rate_millihertz())
            );
            *step += 1;
            let Some((_, minimized)) = STEPS.get(*step) else {
                event_loop.exit();
                *step = 0;
                return;
            };
            window.set_minimized(*minimized);
            (*counting, *since) = (false, now);
        }
    }

    /// Personne ne voit l'éditeur ni ses panneaux détachés : fenêtres réduites ou cachées.
    fn at_rest(&self) -> bool {
        let hidden = |d: &Detached| d.gfx.window.is_minimized() == Some(true);
        self.rest.resting() && self.detached.iter().all(hidden) && !self.state.tuning()
    }

    /// Relève l'image qui vient de finir.
    fn feed_blackbox(&mut self, profiler: &se_debug::ProfilerHandle) {
        let mode = self.state.mode();
        let activity = if mode == PlayMode::Edit {
            se_debug::blackbox::Activity::Editing
        } else {
            se_debug::blackbox::Activity::Playing
        };
        let windows = self.gfx.iter().map(|g| &g.main);
        let windows = windows.chain(self.detached.iter().map(|d| &d.gfx));
        let seen = client::blackbox::Seen {
            scene: self.state.scene_path.as_deref(),
            paused: mode == PlayMode::Paused,
            waited_ms: windows.map(|w| w.surface_wait_ms).sum(),
            three: (self.viewport.as_ref()).and_then(editor::viewport::Viewport::renderer_3d),
            audio: self.state.game_io.audio(),
            size: (self.viewport.as_ref())
                .and_then(editor::viewport::Viewport::texture)
                .map(|t| (t.width(), t.height())),
            ..client::blackbox::Seen::new(activity)
        };
        self.feed
            .frame(&mut self.state.engine.world, profiler, &seen);
    }

    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        FRAMES.fetch_add(1, Relaxed);
        let resting = self.at_rest();
        let (Some(gfx), Some(viewport)) = (&mut self.gfx, &mut self.viewport) else {
            return;
        };
        let now = Instant::now();
        let elapsed = (now - self.last).min(Duration::from_millis(250));
        self.last = now;
        let profiler = self.state.profiler.clone();
        profiler.begin_frame();
        self.assets.poll(&mut self.state);
        self.state.update(elapsed);
        if let Some(reports) = &mut self.state.reports {
            reports.frame(elapsed.as_secs_f32(), self.state.project_generation);
        }
        if self.project_generation != self.state.project_generation {
            self.project_generation = self.state.project_generation;
            viewport.change_project(&gfx.gpu, &self.state.assets_root);
            let title = self.state.project.as_ref().map_or_else(
                || format!("{} — éditeur", se_core::ENGINE_NAME),
                |p| format!("{} — {}", p.settings.name, se_core::ENGINE_NAME),
            );
            gfx.main.window.set_title(&title);
            let folder = se_debug::blackbox::folder_of(&self.state.assets_root);
            self.recorder.set_folder(folder);
            (self.state.engine.world).insert_resource(self.recorder.clone());
        }
        if self
            .state
            .engine
            .world
            .remove_resource::<se_ecs::GpuLossRequest>()
            .is_some()
        {
            gfx.gpu.health.force_loss(&gfx.gpu.device);
        }
        // Au repos, la partie et les outils MCP continuent ; l'image ne se refait que de temps en
        // temps, ou tout de suite pour une capture.
        let hidden =
            resting && !self.state.shots.busy() && now.duration_since(self.drawn) < HIDDEN_IMAGE;
        if resting {
            self.recorder.hidden();
        }
        if hidden {
            profiler.end_frame();
            self.exit_if_over(event_loop);
            return;
        }
        self.drawn = now;
        let rendered = {
            let _s = profiler.scope("rendu");
            editor::shot::render_view(
                viewport,
                &gfx.gpu,
                &mut gfx.main.renderer,
                &mut self.state,
                self.ui.viewport_pixels,
            )
        };
        if let Err(e) = rendered {
            self.state.say(editor::state::Severity::Error, e);
        }
        // GPU perdu (pilote réinitialisé, carte débranchée…) : le rendu est recréé, la scène
        // ouverte et l'interface restent (phase 120).
        if let Some(reason) = gfx.gpu.health.lost() {
            profiler.end_frame();
            if let Err(e) = self.recover_gpu(&reason) {
                eprintln!(
                    "{reason} ; {e:#} ; modifications gardées dans la sauvegarde automatique, relancez l'éditeur"
                );
                event_loop.exit();
            }
            return;
        }
        profiler.record_gpu(viewport.gpu_frame_ms());
        {
            let _s = profiler.scope("interface");
            let main = &mut gfx.main;
            let input = main.take_input();
            let ui_state = &mut self.ui;
            let state = &mut self.state;
            let output = main
                .egui
                .run_ui(input, |ui| ui_state.show(ui, state, viewport));
            // La vue dans sa propre fenêtre : c'est celle-là qu'on capture.
            let away = self.detached.iter().any(|d| d.tab == Tab::Viewport);
            let shots = (!away).then_some(&mut self.state.shots);
            main.paint(&gfx.gpu, output, shots);
            self.sync_windows(event_loop);
            self.draw_detached();
            self.update_mouse();
            self.handle_window_requests();
        }
        profiler.end_frame();
        if !resting {
            self.feed_blackbox(&profiler);
        }
        if !self.shown {
            self.shown = true;
            se_starter::signal_ready();
        }
        if self.ui.exit_requested {
            event_loop.exit();
        }
        self.exit_if_over(event_loop);
    }

    /// Fin d'un lancement chronométré (`--seconds`).
    fn exit_if_over(&self, event_loop: &ActiveEventLoop) {
        if (self.options.seconds).is_some_and(|s| self.started.elapsed().as_secs_f64() >= s) {
            event_loop.exit();
        }
    }
}

/// Taille de la fenêtre du jeu sans deuxième écran, en points.
const GAME_SIZE: LogicalSize<f64> = LogicalSize::new(1280.0, 720.0);

/// Ouvre la fenêtre du jeu : là où elle était la dernière fois, sinon agrandie sur un autre écran
/// que l'éditeur, sinon devant lui. `asked` : la personne l'a lancé, la fenêtre prend le clavier.
fn open_game(
    event_loop: &ActiveEventLoop,
    gfx: &Gfx,
    last: Option<GameWindow>,
    asked: bool,
) -> Result<Detached> {
    let main = &gfx.main.window;
    let screens: Vec<_> = event_loop.available_monitors().collect();
    // Un écran débranché depuis : sa place ne vaut plus.
    let last = last.filter(|w| {
        let (x, y) = (w.at[0] + w.size[0].cast_signed() / 2, w.at[1] + 40);
        screens.iter().any(|m| {
            let (p, s) = (m.position(), m.size());
            (p.x..p.x + s.width.cast_signed()).contains(&x)
                && (p.y..p.y + s.height.cast_signed()).contains(&y)
        })
    });
    let current = main.current_monitor();
    let other = screens.iter().find(|m| Some(*m) != current.as_ref());
    let mut attributes = se_render::with_app_icon(Window::default_attributes())
        .with_title("Jeu")
        .with_inner_size(GAME_SIZE)
        .with_active(asked)
        .with_visible(false);
    let (mut maximized, mut fullscreen) = (false, false);
    if let Some(last) = last {
        attributes = attributes
            .with_position(PhysicalPosition::new(last.at[0], last.at[1]))
            .with_inner_size(PhysicalSize::new(last.size[0], last.size[1]));
        (maximized, fullscreen) = (last.maximized, last.fullscreen);
    } else if let Some(monitor) = other {
        let p = monitor.position();
        attributes = attributes.with_position(PhysicalPosition::new(p.x + 40, p.y + 40));
        maximized = true;
    } else if let Ok(p) = main.outer_position() {
        attributes = attributes.with_position(PhysicalPosition::new(p.x + 80, p.y + 80));
    }
    let window = Arc::new(
        event_loop
            .create_window(attributes)
            .context("création de la fenêtre impossible")?,
    );
    let mut gfx = gfx.open_window(window)?;
    gfx.attach_reader(event_loop);
    // Une fois montrée, pour que le système garde sa taille d'avant.
    if maximized {
        gfx.window.set_maximized(true);
    }
    if fullscreen {
        toggle_fullscreen(&gfx.window);
    }
    Ok(Detached {
        tab: Tab::Game,
        gfx,
        viewport_texture: None,
    })
}

/// Passe la fenêtre du jeu en plein écran, ou l'en sort (F11).
fn toggle_fullscreen(window: &Window) {
    let full = match window.fullscreen() {
        Some(_) => None,
        None => Some(winit::window::Fullscreen::Borderless(None)),
    };
    window.set_fullscreen(full);
}

/// Place de la fenêtre du jeu, à retrouver la prochaine fois. Agrandie ou en plein écran, elle
/// garde la taille `before` qu'elle avait avant.
fn window_place(window: &Window, before: Option<GameWindow>) -> Option<GameWindow> {
    let (maximized, fullscreen) = (window.is_maximized(), window.fullscreen().is_some());
    let at = window.outer_position().ok()?;
    let size = window.inner_size();
    if size.width == 0 || size.height == 0 || window.is_minimized() == Some(true) {
        return before;
    }
    let size = if maximized || fullscreen {
        before.map_or_else(
            || {
                let size = GAME_SIZE.to_physical::<u32>(window.scale_factor());
                [size.width, size.height]
            },
            |b| b.size,
        )
    } else {
        [size.width, size.height]
    };
    Some(GameWindow {
        // Agrandie, son coin déborde un peu de l'écran.
        at: if maximized || fullscreen {
            [at.x + 40, at.y + 40]
        } else {
            [at.x, at.y]
        },
        size,
        maximized,
        fullscreen,
    })
}

/// Ouvre la fenêtre d'un panneau détaché : sur un autre écran que la fenêtre principale
/// s'il y en a un, sinon décalée devant elle.
fn open_detached(
    event_loop: &ActiveEventLoop,
    gfx: &Gfx,
    tab: Tab,
    rank: usize,
) -> Result<Detached> {
    let main = &gfx.main.window;
    let size = if tab == Tab::Viewport {
        LogicalSize::new(960.0, 600.0)
    } else {
        LogicalSize::new(480.0, 640.0)
    };
    let mut attributes = se_render::with_app_icon(Window::default_attributes())
        .with_title(format!("{} — {}", se_core::ENGINE_NAME, tab.title()))
        .with_inner_size(size)
        .with_visible(false);
    let current = main.current_monitor();
    let other = event_loop
        .available_monitors()
        .find(|m| Some(m) != current.as_ref());
    let offset = 40 * (rank as i32 + 1);
    if let Some(monitor) = other {
        let p = monitor.position();
        attributes = attributes.with_position(PhysicalPosition::new(p.x + offset, p.y + offset));
    } else if let Ok(p) = main.outer_position() {
        attributes = attributes.with_position(PhysicalPosition::new(p.x + offset, p.y + offset));
    }
    let window = Arc::new(
        event_loop
            .create_window(attributes)
            .context("création de la fenêtre impossible")?,
    );
    let mut gfx = gfx.open_window(window)?;
    gfx.attach_reader(event_loop);
    Ok(Detached {
        tab,
        gfx,
        viewport_texture: None,
    })
}

/// Envoie `window` sur l'écran suivant (`step` = 1) ou précédent (-1), en gardant sa place
/// relative dans l'écran. Renvoie un message pour la console.
fn move_to_screen(window: &Window, step: i32) -> String {
    let monitors: Vec<_> = window.available_monitors().collect();
    if monitors.len() < 2 {
        return format!(
            "un seul écran détecté ({}) : rien à déplacer",
            monitors.len()
        );
    }
    let current = window.current_monitor();
    let index = current
        .as_ref()
        .and_then(|c| monitors.iter().position(|m| m == c))
        .unwrap_or(0);
    let n = monitors.len() as i32;
    let target = &monitors[(index as i32 + step).rem_euclid(n) as usize];
    let (from, pos) = match (current.as_ref(), window.outer_position()) {
        (Some(c), Ok(p)) => (c.position(), p),
        _ => (PhysicalPosition::new(0, 0), PhysicalPosition::new(40, 40)),
    };
    let to = target.position();
    let x = to.x + (pos.x - from.x).max(0).min(target.size().width as i32 / 2);
    let y = to.y + (pos.y - from.y).max(0).min(target.size().height as i32 / 2);
    window.set_outer_position(PhysicalPosition::new(x, y));
    format!(
        "fenêtre envoyée sur l'écran {} / {}{}",
        (index as i32 + step).rem_euclid(n) + 1,
        n,
        target.name().map(|s| format!(" ({s})")).unwrap_or_default()
    )
}

fn viewport_set_clear(viewport: &mut Viewport, color: [f64; 4]) {
    viewport.set_clear_color(color);
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        if let Err(e) = self.init(event_loop) {
            self.error = Some(e);
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let known = self.gfx.as_ref().is_some_and(|g| g.main.window.id() == id);
        if known && self.for_game_only(&event, None) {
            return;
        }
        if known {
            self.rest.event(&event);
        }
        let Some(gfx) = &mut self.gfx else { return };
        if id != gfx.main.window.id() {
            if let Some(index) = self.detached.iter().position(|d| d.gfx.window.id() == id) {
                self.detached_event(index, &event);
            }
            return;
        }
        let main = &mut gfx.main;
        let response = main.egui_state.on_window_event(&main.window, &event);
        let repaint = response.repaint;
        let wants_keyboard = main.egui.egui_wants_keyboard_input();
        match &event {
            WindowEvent::CloseRequested => {
                // Modifications non enregistrées : l'éditeur demande avant de quitter.
                self.ui
                    .request_discard(editor::panels::DiscardAction::Quit, &mut self.state);
                if self.ui.exit_requested {
                    event_loop.exit();
                } else {
                    main.window.request_redraw();
                }
            }
            WindowEvent::Resized(size) => gfx.main.resize(&gfx.gpu, size.width, size.height),
            WindowEvent::RedrawRequested if !self.at_rest() => self.frame(event_loop),
            WindowEvent::KeyboardInput { event: key, .. } => {
                self.key_event(key, wants_keyboard, None);
            }
            WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } => {
                self.mouse_event(&event, None);
            }
            WindowEvent::Focused(false) => {
                if self.hosts_game(None) {
                    self.ui.game_mouse.window_left();
                }
                self.release_game();
            }
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            _ => {}
        }
        // egui redemande une image à chaque image demandée : au repos, la boucle tournerait à vide.
        if repaint
            && !self.at_rest()
            && let Some(gfx) = &self.gfx
        {
            gfx.main.window.request_redraw();
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _id: winit::event::DeviceId,
        event: winit::event::DeviceEvent,
    ) {
        if let winit::event::DeviceEvent::MouseMotion { delta: (x, y) } = event
            && self.state.mode() == PlayMode::Playing
            && self.ui.game_focus
            && self.ui.game_hovered
        {
            self.state.game_io.move_mouse(x as f32, y as f32);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.try_minimizing(event_loop);
        let now = Instant::now();
        if let Some(gfx) = &self.gfx {
            self.rest.update(&gfx.main.window, now);
        }
        if self.at_rest() {
            if self.rest.due(now) {
                self.frame(event_loop);
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(self.rest.wake_at(now)));
            return;
        }
        if self.rest.woke() {
            event_loop.set_control_flow(ControlFlow::Poll);
        }
        let Some(gfx) = &self.gfx else { return };
        // Éditeur réduit : le système ne lui demande plus d'image, le jeu d'à côté en a besoin.
        if !self.detached.is_empty() && gfx.main.window.is_minimized() == Some(true) {
            self.frame(event_loop);
        } else {
            gfx.main.window.request_redraw();
        }
    }
}

/// Options de `--mcp-lien`.
struct Link {
    client: String,
    dir: PathBuf,
    short: bool,
    discreet: bool,
}

/// `editor --mcp-lien CLIENT` : lancé par un logiciel d'IA, sans fenêtre.
fn link_options(args: impl Iterator<Item = String>) -> Option<Link> {
    use editor::guides::software::{ALL_TOOLS_ARG, DIR_ARG, DISCREET_ARG, LINK_ARG};
    let mut args = args.peekable();
    args.next_if(|a| a == LINK_ARG)?;
    let mut link = Link {
        client: args.next().unwrap_or_default(),
        dir: PathBuf::new(),
        short: true,
        discreet: false,
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            DIR_ARG => link.dir = args.next().unwrap_or_default().into(),
            ALL_TOOLS_ARG => link.short = false,
            DISCREET_ARG => link.discreet = true,
            _ => {}
        }
    }
    if link.dir.as_os_str().is_empty() {
        link.dir = se_starter::data_dir();
    }
    Some(link)
}

fn main() -> Result<()> {
    se_debug::crash::install(
        "editor",
        se_core::ENGINE_VERSION,
        &se_debug::crash::default_dir("editor"),
    );
    if let Some(link) = link_options(std::env::args().skip(1)) {
        // La sortie standard est réservée aux échanges avec le logiciel d'IA.
        return se_mcp::link::serve(
            &link.client,
            &link.dir,
            link.short,
            link.discreet,
            editor::mcp_tools::editor_tool_defs(),
        )
        .map_err(|e| anyhow::anyhow!(e));
    }
    let options = Options::parse()?;
    refresh_hub();
    // Lancement chronométré : c'est un essai automatique, personne ne fermerait la fenêtre.
    let automatic = options.seconds.is_some();
    let result = run(options);
    if let Err(e) = &result
        && !automatic
    {
        se_debug::dialog::fatal(se_core::ENGINE_NAME, &format!("{e:#}"));
    }
    result
}

fn run(options: Options) -> Result<()> {
    client::game::GameSource::keep_prepared_assets();
    let (mut state, welcome) = open_state(&options, &se_starter::data_dir())?;
    state.link_dir = se_starter::data_dir();
    state.machine = editor::guides::software::Machine::current();
    // Un lancement chronométré est un essai automatique : personne n'est là pour choisir.
    if options.seconds.is_none() {
        match editor::reports::Reports::open(&state.link_dir) {
            Ok(mut reports) => {
                if let Err(e) = reports.link().start_session() {
                    eprintln!("statistiques d'usage : {e}");
                }
                state.reports = Some(Box::new(reports));
            }
            Err(e) => eprintln!("rapports de l'éditeur : {e}"),
        }
    }
    if state.mcp_config.enabled {
        state.start_mcp();
        if let (Some(url), Some(client)) = (state.mcp_url(), state.mcp_config.clients.first()) {
            // Jamais le jeton en clair dans la console (le bouton « Copier » du panneau MCP
            // donne la commande complète).
            println!(
                "MCP : {} ({} : jeton du client « {} » dans {})",
                se_mcp::client_config_hint("claude-code", &url).trim(),
                se_mcp::TOKEN_PLACEHOLDER,
                client.name,
                state.mcp_config_path.display()
            );
        }
    }
    se_starter::check_window_libraries()?;
    let event_loop = EventLoop::new().context("boucle d'événements impossible")?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let now = Instant::now();
    let mut ui = EditorUi::default();
    if welcome {
        ui.welcome.show();
    }
    let mut app = App {
        options,
        state,
        ui,
        // Différent de l'état : le titre de la fenêtre est posé à la première image.
        project_generation: u64::MAX,
        gfx: None,
        viewport: None,
        detached: Vec::new(),
        mouse_window: None,
        modifiers: winit::keyboard::ModifiersState::empty(),
        last: now,
        rest: WindowRest::default(),
        drawn: now,
        started: now,
        shown: false,
        error: None,
        assets: AssetWatch::default(),
        recorder: se_debug::BlackBox::default(),
        feed: client::blackbox::Feed::default(),
    };
    event_loop.run_app(&mut app)?;
    // Fermé pour la personne, même si le pilote finit encore un shader.
    let main = app.gfx.iter().map(|g| &g.main.window);
    for window in main.chain(app.detached.iter().map(|d| &d.gfx.window)) {
        window.set_visible(false);
    }
    app.state.stop_mcp();
    if let Some(reports) = &mut app.state.reports {
        reports.close();
    }
    if let Some(e) = app.error {
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use se_mcp::McpConfig;

    /// L'IA branchée depuis l'accueil l'est encore quand on ouvre son jeu par double-clic.
    #[test]
    fn a_double_clicked_project_keeps_the_mcp_token() {
        let root = std::env::temp_dir().join(format!("se_double_clic_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (data, game) = (root.join("reglages"), root.join("jeu"));
        std::fs::create_dir_all(game.join("assets")).unwrap();
        // Une ancienne configuration du projet ne reprend pas la main.
        std::fs::create_dir_all(game.join(".simpleengine")).unwrap();
        McpConfig::load_or_create(&game.join(".simpleengine/mcp.toml")).unwrap();
        std::fs::write(
            game.join("jeu.seproj"),
            "version = 1\nname = \"Jeu\"\nstart_scene = \"depart.sescene\"\n",
        )
        .unwrap();
        std::fs::write(
            game.join("assets/depart.sescene"),
            "{ \"version\": 1, \"entities\": [] }",
        )
        .unwrap();
        let options = |project: Option<PathBuf>, mcp_config: Option<PathBuf>| Options {
            project,
            new_project: false,
            scene: None,
            seconds: None,
            detach: Vec::new(),
            mcp_config,
        };
        let open = |options: Options| open_state(&options, &data).unwrap();
        let (home, welcome) = open(options(None, None));
        assert!(welcome);
        for path in [game.join("jeu.seproj"), game.clone(), game.join("assets")] {
            let (state, welcome) = open(options(Some(path.clone()), None));
            assert!(!welcome);
            assert_eq!(state.mcp_config, home.mcp_config, "{}", path.display());
        }
        // Dossier sans `.seproj` : l'éditeur dit quelle scène ouvrir.
        std::fs::remove_file(game.join("jeu.seproj")).unwrap();
        let (state, _) = open(options(Some(game.clone()), None));
        assert!(
            state
                .console
                .iter()
                .any(|m| m.text.contains("depart.sescene")),
            "la scène du dossier doit être annoncée"
        );
        let other = root.join("autre.toml");
        let (state, _) = open(options(Some(game), Some(other.clone())));
        assert_eq!(state.mcp_config_path, other);
        assert_ne!(state.mcp_config, home.mcp_config);
        let _ = std::fs::remove_dir_all(&root);
    }
}
