//! Binaire de l'éditeur SimpleEngine.
//!
//! ```text
//! cargo run -p editor [-- --project DOSSIER] [--scene FICHIER.sescene] [--seconds N]
//! ```
//!
//! `--modkit DOSSIER` : ouvre un jeu compilé à travers son kit de mod (`game/modkit`).
//! `--project` : dossier du projet (ses assets sont dans `DOSSIER/assets`, sinon `DOSSIER`).
//! La configuration MCP est dans `DOSSIER/.simpleengine/mcp.toml` (créée au besoin, jeton
//! aléatoire) ; le serveur démarre si elle l'active.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use editor::gfx::Gfx;
use editor::panels::EditorUi;
use editor::state::{EditorState, PlayMode};
use editor::viewport::Viewport;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

struct Options {
    project: PathBuf,
    scene: Option<PathBuf>,
    seconds: Option<f64>,
}

impl Options {
    fn parse() -> Result<Self> {
        let mut options = Self {
            project: PathBuf::from("."),
            scene: None,
            seconds: None,
        };
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--project" => {
                    options.project = args.next().context("--project attend un dossier")?.into()
                }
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
                    options.project = kit;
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
                other => {
                    bail!(
                        "option « {other} » inconnue ; options : --project, --modkit, --scene, --seconds"
                    )
                }
            }
        }
        Ok(options)
    }

    fn assets_root(&self) -> PathBuf {
        let assets = self.project.join("assets");
        if assets.is_dir() {
            assets
        } else {
            self.project.clone()
        }
    }
}

struct App {
    options: Options,
    state: EditorState,
    ui: EditorUi,
    gfx: Option<Gfx>,
    viewport: Option<Viewport>,
    last: Instant,
    started: Instant,
    error: Option<anyhow::Error>,
}

impl App {
    fn init(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let window = Arc::new(
            event_loop
                .create_window(
                    Window::default_attributes()
                        .with_title(format!("{} — éditeur", se_core::ENGINE_NAME))
                        .with_inner_size(LogicalSize::new(1440.0, 860.0)),
                )
                .context("création de la fenêtre impossible")?,
        );
        let gfx = Gfx::new(window)?;
        println!("GPU : {}", gfx.gpu.adapter_summary());
        let mut viewport = Viewport::new(&gfx.gpu, &self.state.assets_root);
        let bg = editor::theme::color::VIEWPORT;
        let lin = |c: u8| {
            let c = f64::from(c) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        viewport_set_clear(&mut viewport, [lin(bg.r()), lin(bg.g()), lin(bg.b()), 1.0]);
        self.viewport = Some(viewport);
        self.gfx = Some(gfx);
        self.last = Instant::now();
        self.started = Instant::now();
        Ok(())
    }

    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        let (Some(gfx), Some(viewport)) = (&mut self.gfx, &mut self.viewport) else {
            return;
        };
        let now = Instant::now();
        let elapsed = (now - self.last).min(Duration::from_millis(250));
        self.last = now;
        let profiler = self.state.profiler.clone();
        profiler.begin_frame();
        self.state.update(elapsed);
        let rendered = {
            let _s = profiler.scope("rendu");
            viewport.render(
                &gfx.gpu,
                &mut gfx.renderer,
                &mut self.state.engine,
                self.ui.viewport_pixels,
            )
        };
        if let Err(e) = rendered {
            self.state.say(editor::state::Severity::Error, e);
        }
        profiler.record_gpu(viewport.gpu_frame_ms());
        {
            let _s = profiler.scope("interface");
            let input = gfx.egui_state.take_egui_input(&gfx.window);
            let ui_state = &mut self.ui;
            let state = &mut self.state;
            let output = gfx
                .egui
                .run_ui(input, |ui| ui_state.show(ui, state, viewport));
            gfx.paint(output);
        }
        profiler.end_frame();
        if self
            .options
            .seconds
            .is_some_and(|s| self.started.elapsed().as_secs_f64() >= s)
        {
            event_loop.exit();
        }
    }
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

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(gfx) = &mut self.gfx else { return };
        let response = gfx.egui_state.on_window_event(&gfx.window, &event);
        let repaint = response.repaint;
        let wants_keyboard = gfx.egui.egui_wants_keyboard_input();
        match &event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(gfx) = &mut self.gfx {
                    gfx.resize(size.width, size.height);
                }
            }
            WindowEvent::RedrawRequested => self.frame(event_loop),
            WindowEvent::KeyboardInput { event: key, .. } => {
                let pressed = key.state == ElementState::Pressed;
                // Pendant la lecture, le clavier va au jeu quand la souris est sur le viewport.
                let to_game =
                    self.state.mode() == PlayMode::Playing && self.ui.game_focus && !wants_keyboard;
                if to_game || !pressed {
                    self.state.game_io.handle_key_event(key);
                    client::keys::apply_key(
                        &mut self.state.engine.world,
                        &key.logical_key,
                        pressed,
                    );
                }
            }
            WindowEvent::Focused(false) => {
                client::keys::release_all(&mut self.state.engine.world);
                self.state.game_io.release_all(&mut self.state.engine.world);
            }
            _ => {}
        }
        if repaint && let Some(gfx) = &self.gfx {
            gfx.window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(gfx) = &self.gfx {
            gfx.window.request_redraw();
        }
    }
}

fn main() -> Result<()> {
    se_debug::crash::install(
        "editor",
        se_core::ENGINE_VERSION,
        &se_debug::crash::default_dir("editor"),
    );
    let options = Options::parse()?;
    let assets_root = options.assets_root();
    let config_path = options.project.join(".simpleengine/mcp.toml");
    let mut state = EditorState::new(assets_root.clone(), config_path)?;
    println!(
        "{} {} — éditeur, projet « {} »",
        se_core::ENGINE_NAME,
        se_core::ENGINE_VERSION,
        options.project.display()
    );
    let scene = options.scene.clone().or_else(|| {
        let default = assets_root.join("scenes/empty.sescene");
        default.exists().then_some(default)
    });
    if let Some(scene) = scene {
        state.open_scene(Path::new(&scene));
    }
    if state.mcp_config.enabled {
        state.start_mcp();
        if let (Some(url), Some(client)) = (state.mcp_url(), state.mcp_config.clients.first()) {
            // Jamais le jeton en clair dans la console (le bouton « Copier » du panneau MCP
            // donne la commande complète).
            println!(
                "MCP : {} ({} : jeton du client « {} » dans .simpleengine/mcp.toml du projet)",
                se_mcp::client_config_hint("claude-code", &url).trim(),
                se_mcp::TOKEN_PLACEHOLDER,
                client.name
            );
        }
    }
    let event_loop = EventLoop::new().context("boucle d'événements impossible")?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let now = Instant::now();
    let mut app = App {
        options,
        state,
        ui: EditorUi::default(),
        gfx: None,
        viewport: None,
        last: now,
        started: now,
        error: None,
    };
    event_loop.run_app(&mut app)?;
    app.state.stop_mcp();
    if let Some(e) = app.error {
        return Err(e);
    }
    Ok(())
}
