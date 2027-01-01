//! Launcher SimpleEngine.
//!
//! ```text
//! cargo run -p launcher -- [options]
//!
//!   --master URL        serveur maître (phase 37, `semaster`) ; ex. http://127.0.0.1:7800
//!   --game NOM          ne liste que les serveurs de ce jeu
//!   --news F|URL        news.json (fichier ou URL http(s))
//!   --manifest F|URL    launcher.json (fichier ou URL http(s))
//!   --servers F|URL     liste fixe, même JSON que GET /v1/servers du serveur maître
//!   --client EXE        client à lancer (défaut : « client » à côté du launcher)
//!   --name NOM          nom du joueur (défaut « Joueur »)
//!   --installed V       version installée (défaut : version du moteur)
//!   --assets D          dossier des assets (police)
//!   --headless          affiche l'état en JSON et quitte (tests, IA)
//!   --screenshot F.png  rendu hors écran de l'écran du launcher, puis quitte
//!   --size LxH          taille de la fenêtre (défaut 1280x720)
//!   --seconds N         ferme la fenêtre après N secondes
//! ```
//!
//! Clavier / manette : flèches pour choisir, Entrée pour valider, Échap pour quitter.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use glam::Vec2;
use launcher::{DataSource, LauncherAction, LauncherState, LauncherView, play_command};
use se_render::{Camera2d, FrameStatus, OffscreenRenderer, WindowRenderer};
use se_ui::{Font, UiInput, UiRenderer};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

const OPTIONS: &str = "--master, --game, --news, --manifest, --servers, --client, --name, --installed, \
                       --assets, --headless, --screenshot, --size, --seconds, --help";
const CLEAR: [f64; 4] = [0.035, 0.035, 0.045, 1.0];

struct Options {
    source: DataSource,
    client: PathBuf,
    name: String,
    installed: String,
    assets: PathBuf,
    headless: bool,
    screenshot: Option<PathBuf>,
    size: (u32, u32),
    seconds: Option<f64>,
}

fn default_assets() -> PathBuf {
    let exe_assets = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("assets")));
    match exe_assets {
        Some(p) if p.join("fonts/Manrope.ttf").exists() => p,
        _ => se_starter::engine_assets(),
    }
}

fn default_client() -> PathBuf {
    let name = if cfg!(windows) {
        "client.exe"
    } else {
        "client"
    };
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join(name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

impl Options {
    fn parse() -> Result<Option<Self>> {
        let mut o = Self {
            source: DataSource::default(),
            client: default_client(),
            name: "Joueur".into(),
            installed: se_core::ENGINE_VERSION.into(),
            assets: default_assets(),
            headless: false,
            screenshot: None,
            size: (1280, 720),
            seconds: None,
        };
        let mut it = std::env::args().skip(1);
        while let Some(arg) = it.next() {
            let mut value = |flag: &str| {
                it.next()
                    .with_context(|| format!("{flag} attend une valeur"))
            };
            match arg.as_str() {
                "--master" => o.source.master = Some(value("--master")?),
                "--game" => o.source.filter.game = Some(value("--game")?),
                "--news" => o.source.news = Some(value("--news")?),
                "--manifest" => o.source.manifest = Some(value("--manifest")?),
                "--servers" => o.source.servers = Some(value("--servers")?),
                "--client" => o.client = value("--client")?.into(),
                "--name" => o.name = value("--name")?,
                "--installed" => o.installed = value("--installed")?,
                "--assets" => o.assets = value("--assets")?.into(),
                "--headless" => o.headless = true,
                "--screenshot" => o.screenshot = Some(value("--screenshot")?.into()),
                "--size" => {
                    let v = value("--size")?;
                    let (w, h) = v
                        .split_once('x')
                        .with_context(|| format!("--size « {v} » : LxH attendu, ex. 1280x720"))?;
                    o.size = (w.parse()?, h.parse()?);
                }
                "--seconds" => o.seconds = Some(value("--seconds")?.parse()?),
                "-h" | "--help" => {
                    print!("{}", include_str!("help.txt"));
                    return Ok(None);
                }
                other => bail!("option « {other} » inconnue ; options : {OPTIONS}"),
            }
        }
        Ok(Some(o))
    }

    fn font(&self) -> Result<Font> {
        let path = self.assets.join("fonts/Manrope.ttf");
        Font::from_file(&path).with_context(|| format!("police « {} »", path.display()))
    }
}

fn camera() -> Camera2d {
    Camera2d::new(Vec2::ZERO, 10.0)
}

fn screenshot(options: &Options, state: &LauncherState, path: &PathBuf) -> Result<()> {
    let mut view = LauncherView::new(options.font()?);
    view.build(state, LauncherView::ui_size(options.size))?;
    let mut renderer = OffscreenRenderer::new(options.size.0, options.size.1)?;
    renderer.sprites_mut().clear_color = CLEAR;
    let mut ui_renderer = UiRenderer::new(&options.assets);
    let sprites = ui_renderer.sprites(&mut renderer, &view.ui, &camera(), options.size)?;
    let image = renderer.render(&camera(), &sprites)?;
    std::fs::write(path, image.to_png()?)?;
    println!("capture du launcher : « {} »", path.display());
    Ok(())
}

struct App {
    options: Options,
    state: LauncherState,
    window: Option<Arc<Window>>,
    renderer: Option<WindowRenderer>,
    view: Option<LauncherView>,
    ui_renderer: UiRenderer,
    input: UiInput,
    cursor: Option<Vec2>,
    started: Instant,
    error: Option<anyhow::Error>,
}

impl App {
    fn init(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let attrs = se_render::with_app_icon(Window::default_attributes())
            .with_title("SimpleEngine — Launcher")
            .with_inner_size(PhysicalSize::new(self.options.size.0, self.options.size.1))
            .with_visible(false);
        let window = Arc::new(event_loop.create_window(attrs)?);
        let mut renderer = WindowRenderer::new(window.clone())?;
        window.set_visible(true);
        renderer.sprites_mut().clear_color = CLEAR;
        self.view = Some(LauncherView::new(self.options.font()?));
        self.window = Some(window);
        self.renderer = Some(renderer);
        Ok(())
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let (Some(renderer), Some(view)) = (&mut self.renderer, &mut self.view) else {
            return Ok(());
        };
        let size = renderer.size();
        view.build(&self.state, LauncherView::ui_size(size))?;
        let mut input = std::mem::take(&mut self.input);
        input.pointer = self.cursor.map(|c| {
            view.ui
                .screen_to_ui(c, Vec2::new(size.0 as f32, size.1 as f32))
        });
        match view.handle(&mut self.state, &input) {
            LauncherAction::Play => {
                if let Some(server) = self.state.selected_server() {
                    let mut cmd = play_command(&self.options.client, server, &self.options.name);
                    match cmd.spawn() {
                        Ok(_) => event_loop.exit(),
                        Err(e) => {
                            view.status = format!(
                                "client « {} » introuvable : {e} (option --client)",
                                self.options.client.display()
                            );
                        }
                    }
                }
            }
            LauncherAction::Refresh => self.state.refresh(&self.options.source),
            LauncherAction::Quit => event_loop.exit(),
            LauncherAction::None => {}
        }
        if self
            .options
            .seconds
            .is_some_and(|s| self.started.elapsed().as_secs_f64() >= s)
        {
            event_loop.exit();
        }
        let sprites = self
            .ui_renderer
            .sprites(renderer, &view.ui, &camera(), size)?;
        if let FrameStatus::Skipped = renderer.render(&camera(), &sprites)? {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        Ok(())
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none()
            && let Err(e) = self.init(event_loop)
        {
            self.error = Some(e);
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(r) = &mut self.renderer {
                    r.resize(size.width, size.height);
                }
            }
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed && !event.repeat =>
            {
                match event.physical_key {
                    PhysicalKey::Code(KeyCode::ArrowUp) => self.input.up = true,
                    PhysicalKey::Code(KeyCode::ArrowDown) => self.input.down = true,
                    PhysicalKey::Code(KeyCode::ArrowLeft) => self.input.left = true,
                    PhysicalKey::Code(KeyCode::ArrowRight) => self.input.right = true,
                    PhysicalKey::Code(KeyCode::Enter | KeyCode::Space) => self.input.accept = true,
                    PhysicalKey::Code(KeyCode::Escape) => self.input.back = true,
                    PhysicalKey::Code(KeyCode::F5) => self.state.refresh(&self.options.source),
                    _ => {}
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = Some(Vec2::new(position.x as f32, position.y as f32));
            }
            WindowEvent::CursorLeft { .. } => self.cursor = None,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => self.input.click = true,
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.redraw(event_loop) {
                    self.error = Some(e);
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }
}

fn main() -> Result<()> {
    let Some(options) = Options::parse()? else {
        return Ok(());
    };
    let mut state = LauncherState::new(&options.installed);
    state.refresh(&options.source);
    if options.headless {
        println!("{}", serde_json::to_string_pretty(&state)?);
        return Ok(());
    }
    if let Some(path) = options.screenshot.clone() {
        return screenshot(&options, &state, &path);
    }
    se_starter::check_window_libraries()?;
    let event_loop = EventLoop::new().context("création de la boucle d'événements impossible")?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App {
        ui_renderer: UiRenderer::new(&options.assets),
        options,
        state,
        window: None,
        renderer: None,
        view: None,
        input: UiInput::default(),
        cursor: None,
        started: Instant::now(),
        error: None,
    };
    event_loop.run_app(&mut app)?;
    if let Some(e) = app.error {
        return Err(e);
    }
    Ok(())
}
