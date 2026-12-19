//! Phase 1 — fenêtre winit + sprite PNG + caméra 2D + bascule nearest/linear.
//!
//! ```text
//! cargo run -p se_render --example sprite [-- <image.png>] [--filter linear] [--no-vsync]
//!                                          [--seconds N] [--stress-resize]
//! ```
//!
//! Touches : `F` ou `Espace` bascule nearest/linear, flèches ou ZQSD/WASD déplacent la caméra,
//! molette ou `+`/`-` zooment, `V` coupe/active la synchro verticale, `Échap` quitte.
//! Le titre de la fenêtre affiche les FPS et le filtrage actif.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use glam::Vec2;
use se_render::{Camera2d, FrameStatus, Sprite, TextureFilter, WindowRenderer};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, KeyEvent, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

/// Options de la ligne de commande.
struct Options {
    image: PathBuf,
    filter: TextureFilter,
    vsync: bool,
    /// Ferme la fenêtre après N secondes et affiche le bilan (tests automatisés).
    seconds: Option<f64>,
    /// Redimensionne la fenêtre en boucle, y compris à des tailles minuscules.
    stress_resize: bool,
}

impl Options {
    fn parse() -> Result<Self> {
        let mut options = Self {
            image: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/test/smiley_16.png"),
            filter: TextureFilter::Nearest,
            vsync: true,
            seconds: None,
            stress_resize: false,
        };
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--filter" => {
                    let value = args.next().context("--filter attend nearest ou linear")?;
                    options.filter = value.parse()?;
                }
                "--no-vsync" => options.vsync = false,
                "--seconds" => {
                    let value = args.next().context("--seconds attend un nombre")?;
                    options.seconds =
                        Some(value.parse().with_context(|| {
                            format!("--seconds : « {value} » n'est pas un nombre")
                        })?);
                }
                "--stress-resize" => options.stress_resize = true,
                other if other.starts_with("--") => bail!(
                    "option « {other} » inconnue ; options : --filter, --no-vsync, --seconds, --stress-resize"
                ),
                path => options.image = PathBuf::from(path),
            }
        }
        Ok(options)
    }
}

/// Mesure des FPS sur des fenêtres d'une seconde.
struct FpsCounter {
    window_start: Instant,
    frames: u32,
    last_fps: f64,
    total_frames: u64,
    started: Instant,
}

impl FpsCounter {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            window_start: now,
            frames: 0,
            last_fps: 0.0,
            total_frames: 0,
            started: now,
        }
    }

    /// Compte une image ; renvoie `true` quand une nouvelle mesure est disponible.
    fn frame(&mut self) -> bool {
        self.frames += 1;
        self.total_frames += 1;
        let elapsed = self.window_start.elapsed();
        if elapsed >= Duration::from_secs(1) {
            self.last_fps = f64::from(self.frames) / elapsed.as_secs_f64();
            self.frames = 0;
            self.window_start = Instant::now();
            true
        } else {
            false
        }
    }

    fn average(&self) -> f64 {
        self.total_frames as f64 / self.started.elapsed().as_secs_f64().max(1e-6)
    }
}

struct App {
    options: Options,
    window: Option<Arc<Window>>,
    renderer: Option<WindowRenderer>,
    sprites: Vec<Sprite>,
    camera: Camera2d,
    fps: FpsCounter,
    started: Instant,
    resize_step: usize,
    last_resize: Instant,
    resize_events: u32,
    error: Option<anyhow::Error>,
}

/// Tailles parcourues par `--stress-resize` (dont des tailles extrêmes).
const STRESS_SIZES: [(u32, u32); 6] = [
    (1280, 720),
    (320, 240),
    (1, 1),
    (1920, 1080),
    (200, 900),
    (800, 600),
];

impl App {
    fn new(options: Options) -> Self {
        let camera = Camera2d::new(Vec2::ZERO, 8.0);
        Self {
            options,
            window: None,
            renderer: None,
            sprites: Vec::new(),
            camera,
            fps: FpsCounter::new(),
            started: Instant::now(),
            resize_step: 0,
            last_resize: Instant::now(),
            resize_events: 0,
            error: None,
        }
    }

    fn init(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let attributes = Window::default_attributes()
            .with_title("SimpleEngine — sprite")
            .with_inner_size(PhysicalSize::new(1280, 720));
        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .context("création de la fenêtre impossible")?,
        );
        let mut renderer = WindowRenderer::new(window.clone())?;
        renderer.set_vsync(self.options.vsync);
        renderer
            .sprites_mut()
            .set_default_filter(self.options.filter);
        let texture = renderer.load_png_file(&self.options.image)?;
        println!(
            "GPU : {} — image : {}",
            renderer.gpu().adapter_summary(),
            self.options.image.display()
        );

        // Un grand sprite de 4 m au centre (bascule de filtrage bien visible),
        // et une rangée de petits sprites de 1 m en dessous.
        self.sprites
            .push(Sprite::new(texture, Vec2::new(0.0, 0.5), Vec2::splat(4.0)));
        for i in -3..=3 {
            self.sprites.push(Sprite::new(
                texture,
                Vec2::new(i as f32 * 1.5, -2.75),
                Vec2::ONE,
            ));
        }

        self.window = Some(window);
        self.renderer = Some(renderer);
        self.started = Instant::now();
        self.fps = FpsCounter::new();
        self.update_title();
        Ok(())
    }

    fn update_title(&self) {
        if let (Some(window), Some(renderer)) = (&self.window, &self.renderer) {
            window.set_title(&format!(
                "SimpleEngine — sprite | {:.0} FPS | filtrage : {} | vsync : {}",
                self.fps.last_fps,
                renderer.sprites().default_filter(),
                if self.options.vsync { "oui" } else { "non" },
            ));
        }
    }

    fn on_key(&mut self, event_loop: &ActiveEventLoop, key: &Key) {
        let step = self.camera.view_height * 0.05;
        match key {
            Key::Named(NamedKey::Escape) => event_loop.exit(),
            Key::Named(NamedKey::Space) => self.toggle_filter(),
            Key::Named(NamedKey::ArrowLeft) => self.camera.position.x -= step,
            Key::Named(NamedKey::ArrowRight) => self.camera.position.x += step,
            Key::Named(NamedKey::ArrowUp) => self.camera.position.y += step,
            Key::Named(NamedKey::ArrowDown) => self.camera.position.y -= step,
            Key::Character(c) => match c.to_lowercase().as_str() {
                "f" => self.toggle_filter(),
                "v" => {
                    self.options.vsync = !self.options.vsync;
                    if let Some(renderer) = &mut self.renderer {
                        renderer.set_vsync(self.options.vsync);
                    }
                    self.update_title();
                }
                "a" | "q" => self.camera.position.x -= step,
                "d" => self.camera.position.x += step,
                "w" | "z" => self.camera.position.y += step,
                "s" => self.camera.position.y -= step,
                "+" | "=" => self.zoom(0.9),
                "-" => self.zoom(1.0 / 0.9),
                _ => {}
            },
            _ => {}
        }
    }

    fn toggle_filter(&mut self) {
        if let Some(renderer) = &mut self.renderer {
            let next = renderer.sprites().default_filter().toggled();
            renderer.sprites_mut().set_default_filter(next);
            println!("filtrage : {next}");
        }
        self.update_title();
    }

    fn zoom(&mut self, factor: f32) {
        self.camera.view_height = (self.camera.view_height * factor).clamp(0.5, 200.0);
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) {
        if self.options.stress_resize && self.last_resize.elapsed() > Duration::from_millis(300) {
            if let Some(window) = &self.window {
                let (w, h) = STRESS_SIZES[self.resize_step % STRESS_SIZES.len()];
                let _ = window.request_inner_size(PhysicalSize::new(w, h));
                self.resize_step += 1;
                self.last_resize = Instant::now();
            }
        }

        let Some(renderer) = &mut self.renderer else {
            return;
        };
        match renderer.render(&self.camera, &self.sprites) {
            Ok(FrameStatus::Presented) => {
                if self.fps.frame() {
                    println!("{:.1} FPS", self.fps.last_fps);
                    self.update_title();
                }
            }
            Ok(FrameStatus::Skipped) => {}
            Err(err) => {
                self.error = Some(err.into());
                event_loop.exit();
                return;
            }
        }

        if let Some(limit) = self.options.seconds {
            if self.started.elapsed().as_secs_f64() >= limit {
                event_loop.exit();
            }
        }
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
                self.resize_events += 1;
                if let Some(renderer) = &mut self.renderer {
                    renderer.resize(size.width, size.height);
                }
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key,
                        state: ElementState::Pressed,
                        ..
                    },
                ..
            } => self.on_key(event_loop, &logical_key),
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
                };
                self.zoom(0.9_f32.powf(lines));
            }
            WindowEvent::RedrawRequested => self.redraw(event_loop),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        // Rendu continu : on redemande une image dès que la boucle est libre.
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}

fn main() -> Result<()> {
    let options = Options::parse()?;
    let event_loop = EventLoop::new().context("création de la boucle d'événements impossible")?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App::new(options);
    event_loop.run_app(&mut app)?;
    if let Some(err) = app.error {
        return Err(err);
    }
    println!(
        "bilan : {} images en {:.1} s, moyenne {:.1} FPS, {} redimensionnements",
        app.fps.total_frames,
        app.started.elapsed().as_secs_f64(),
        app.fps.average(),
        app.resize_events
    );
    Ok(())
}
