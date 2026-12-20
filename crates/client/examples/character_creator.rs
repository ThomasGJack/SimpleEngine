//! Phase 32 — créateur de personnage en jeu (UI `se_ui`, aperçu 3D animé, lip sync).
//!
//! ```text
//! cargo run -p client --example character_creator
//! cargo run -p client --example character_creator -- --seed 7 --mcp
//! cargo run -p client --example character_creator -- --screenshot creer.png --actions "down,right,down,right"
//! ```
//!
//! Flèches / ZQSD : ligne et valeur ; Entrée / Espace : valider ; Ctrl+Z : annuler ;
//! Échap : quitter. Souris : clic sur une ligne. `--mcp` démarre aussi le serveur MCP
//! (127.0.0.1, jeton dans `mcp.toml`) : l'IA modifie le même personnage (`character_set`,
//! `lipsync_say`, `cloth_attach`… avec l'`id` 1) pendant que l'utilisateur regarde.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use client::creator::{CharacterCreator, CreatorAction};
use glam::Vec2;
use se_mcp::{McpConfig, McpLog, McpServer, RunState, ToolContext, handle_request};
use se_render::{FrameStatus, OffscreenRenderer, WindowRenderer};
use se_ui::UiRenderer;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

struct Options {
    assets: PathBuf,
    seed: u64,
    screenshot: Option<PathBuf>,
    actions: Vec<CreatorAction>,
    size: (u32, u32),
    seconds: Option<f64>,
    mcp: bool,
}

fn parse_action(name: &str) -> Result<CreatorAction> {
    Ok(match name.trim() {
        "up" => CreatorAction::Up,
        "down" => CreatorAction::Down,
        "left" => CreatorAction::Left,
        "right" => CreatorAction::Right,
        "accept" => CreatorAction::Accept,
        "back" => CreatorAction::Back,
        "undo" => CreatorAction::Undo,
        other => bail!(
            "action « {other} » inconnue ; actions : up, down, left, right, accept, back, undo"
        ),
    })
}

impl Options {
    fn parse() -> Result<Self> {
        let mut o = Self {
            assets: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets"),
            seed: 1,
            screenshot: None,
            actions: Vec::new(),
            size: (1280, 720),
            seconds: None,
            mcp: false,
        };
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            let mut value = |name: &str| {
                args.next()
                    .with_context(|| format!("{name} attend une valeur"))
            };
            match arg.as_str() {
                "--assets" => o.assets = PathBuf::from(value("--assets")?),
                "--seed" => o.seed = value("--seed")?.parse()?,
                "--screenshot" => o.screenshot = Some(PathBuf::from(value("--screenshot")?)),
                "--actions" => {
                    o.actions = value("--actions")?
                        .split(',')
                        .filter(|s| !s.trim().is_empty())
                        .map(parse_action)
                        .collect::<Result<_>>()?;
                }
                "--seconds" => o.seconds = Some(value("--seconds")?.parse()?),
                "--mcp" => o.mcp = true,
                "--size" => {
                    let v = value("--size")?;
                    let (w, h) = v
                        .split_once('x')
                        .with_context(|| format!("--size « {v} » : forme attendue 1280x720"))?;
                    o.size = (w.parse()?, h.parse()?);
                }
                other => bail!(
                    "option « {other} » inconnue ; options : --assets, --seed, --screenshot, --actions, --size, --seconds, --mcp"
                ),
            }
        }
        Ok(o)
    }
}

/// Rendu hors écran après une suite d'actions (pilotage sans fenêtre).
fn screenshot(options: &Options, path: &PathBuf) -> Result<()> {
    let mut creator = CharacterCreator::new(&options.assets, options.seed)?;
    for action in &options.actions {
        creator.apply(*action);
        creator.update(0.1);
    }
    let mut renderer = OffscreenRenderer::new(options.size.0, options.size.1)?;
    let mut ui_renderer = UiRenderer::new(&options.assets);
    let image = creator.render(&mut renderer, &mut ui_renderer, options.size)?;
    std::fs::write(path, image.to_png()?)?;
    println!(
        "capture « {} » ; focus : {:?} ; état : {}",
        path.display(),
        creator.focused_label(),
        creator.status()
    );
    Ok(())
}

struct Mcp {
    server: McpServer,
    run: RunState,
    log: McpLog,
}

struct App {
    options: Options,
    window: Option<Arc<Window>>,
    renderer: Option<WindowRenderer>,
    ui_renderer: UiRenderer,
    creator: Option<CharacterCreator>,
    mcp: Option<Mcp>,
    pending: Option<CreatorAction>,
    modifiers: ModifiersState,
    cursor: Option<Vec2>,
    click: bool,
    last_frame: Instant,
    started: Instant,
    error: Option<anyhow::Error>,
}

impl App {
    fn init(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let attrs = Window::default_attributes()
            .with_title("SimpleEngine — Créateur de personnage")
            .with_inner_size(PhysicalSize::new(self.options.size.0, self.options.size.1));
        let window = Arc::new(event_loop.create_window(attrs)?);
        self.renderer = Some(WindowRenderer::new(window.clone())?);
        self.creator = Some(CharacterCreator::new(
            &self.options.assets,
            self.options.seed,
        )?);
        if self.options.mcp {
            let config = McpConfig::load_or_create(std::path::Path::new("mcp.toml"))?;
            let server = McpServer::start_http(config).map_err(anyhow::Error::msg)?;
            println!(
                "MCP : {} — le personnage est l'entité 1",
                server.url().unwrap_or_default()
            );
            self.mcp = Some(Mcp {
                server,
                run: RunState::default(),
                log: McpLog::default(),
            });
        }
        self.window = Some(window);
        Ok(())
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let (Some(renderer), Some(creator)) = (&mut self.renderer, &mut self.creator) else {
            return Ok(());
        };
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f64().min(0.1);
        self.last_frame = now;
        let size = renderer.size();
        let screen = Vec2::new(size.0 as f32, size.1 as f32);
        creator.frame_input(
            self.pending.take(),
            self.cursor.map(|c| (c, screen)),
            std::mem::take(&mut self.click),
        );
        creator.update(dt);
        if let Some(mcp) = &mut self.mcp {
            let assets = self.options.assets.clone();
            while let Ok(request) = mcp.server.requests.try_recv() {
                let mut ctx = ToolContext {
                    engine: &mut creator.engine,
                    history: &mut creator.history,
                    run: &mut mcp.run,
                    log: &mut mcp.log,
                    assets_root: &assets,
                    screenshot: None,
                    asset_server: None,
                };
                handle_request(&mut ctx, request);
            }
        }
        if creator.wants_quit()
            || self
                .options
                .seconds
                .is_some_and(|s| self.started.elapsed().as_secs_f64() >= s)
        {
            event_loop.exit();
            return Ok(());
        }
        let (camera, sprites) = creator.sprites(renderer, &mut self.ui_renderer, size)?;
        if let FrameStatus::Skipped = renderer.render(&camera, &sprites)? {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        Ok(())
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        if let Err(err) = self.init(event_loop) {
            self.error = Some(err);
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
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let action = match event.logical_key.as_ref() {
                    Key::Named(NamedKey::ArrowUp) => Some(CreatorAction::Up),
                    Key::Named(NamedKey::ArrowDown) => Some(CreatorAction::Down),
                    Key::Named(NamedKey::ArrowLeft) => Some(CreatorAction::Left),
                    Key::Named(NamedKey::ArrowRight) => Some(CreatorAction::Right),
                    Key::Named(NamedKey::Enter | NamedKey::Space) => Some(CreatorAction::Accept),
                    Key::Named(NamedKey::Escape) => Some(CreatorAction::Back),
                    Key::Character(c)
                        if self.modifiers.control_key() && c.eq_ignore_ascii_case("z") =>
                    {
                        Some(CreatorAction::Undo)
                    }
                    Key::Character(c) => match c.to_lowercase().as_str() {
                        "z" => Some(CreatorAction::Up),
                        "s" => Some(CreatorAction::Down),
                        "q" => Some(CreatorAction::Left),
                        "d" => Some(CreatorAction::Right),
                        _ => None,
                    },
                    _ => None,
                };
                if action.is_some() {
                    self.pending = action;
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
            } => self.click = true,
            WindowEvent::RedrawRequested => {
                if let Err(err) = self.redraw(event_loop) {
                    self.error = Some(err);
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}

fn main() -> Result<()> {
    let options = Options::parse()?;
    if let Some(path) = options.screenshot.clone() {
        return screenshot(&options, &path);
    }
    let event_loop = EventLoop::new().context("création de la boucle d'événements impossible")?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App {
        ui_renderer: UiRenderer::new(&options.assets),
        options,
        window: None,
        renderer: None,
        creator: None,
        mcp: None,
        pending: None,
        modifiers: ModifiersState::empty(),
        cursor: None,
        click: false,
        last_frame: Instant::now(),
        started: Instant::now(),
        error: None,
    };
    event_loop.run_app(&mut app)?;
    match app.error {
        Some(err) => Err(err),
        None => Ok(()),
    }
}
