//! Phase 7 — Pong avec menu principal traduit FR/EN, clavier + manette, musique et effets réglables.
//!
//! ```text
//! cargo run -p client --example pong_menu
//! cargo run -p client --example pong_menu -- --lang en
//! cargo run -p client --example pong_menu -- --screenshot menu.png [--lang en] [--screen main|options|accessibility|game|pause]
//! cargo run -p client --example pong_menu -- --lang ja --text-scale 1.5 --color-filter deuteranopia --high-contrast
//! ```
//!
//! Accessibilité (phase 64) : `--text-scale F`, `--high-contrast`, `--color-filter none|protanopia|deuteranopia|tritanopia|grayscale`,
//! `--filter-mode correction|simulation`, `--captions` (légendes des sons).
//!
//! Menus : flèches / ZQSD / croix / stick gauche, Entrée / Espace / A pour valider, Échap / B pour revenir,
//! souris aussi. Partie : Z/S (ou stick gauche) à gauche, ↑/↓ (ou stick droit) à droite, Échap / Start = pause.
//! Les réglages (volumes, langue) sont enregistrés dans `%APPDATA%\SimpleEngine\pong\settings.toml`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use client::pong::{Pong, Screen};
use glam::Vec2;
use se_audio::AudioEngine;
use se_input::Gamepads;
use se_render::{FrameStatus, OffscreenRenderer, WindowRenderer};
use se_ui::UiRenderer;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

struct Options {
    assets: PathBuf,
    lang: Option<String>,
    screenshot: Option<PathBuf>,
    screen: String,
    size: (u32, u32),
    seconds: Option<f64>,
    a11y: Vec<(String, String)>,
}

impl Options {
    fn parse() -> Result<Self> {
        let mut o = Self {
            assets: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets"),
            lang: None,
            screenshot: None,
            screen: "main".to_owned(),
            size: (1280, 720),
            seconds: None,
            a11y: Vec::new(),
        };
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            let mut value = |name: &str| {
                args.next()
                    .with_context(|| format!("{name} attend une valeur"))
            };
            match arg.as_str() {
                "--assets" => o.assets = PathBuf::from(value("--assets")?),
                "--lang" => o.lang = Some(value("--lang")?),
                "--screenshot" => o.screenshot = Some(PathBuf::from(value("--screenshot")?)),
                "--screen" => o.screen = value("--screen")?,
                "--seconds" => o.seconds = Some(value("--seconds")?.parse()?),
                "--text-scale" => o.a11y.push(("text_scale".into(), value("--text-scale")?)),
                "--color-filter" => o
                    .a11y
                    .push(("color_filter".into(), value("--color-filter")?)),
                "--filter-mode" => o.a11y.push(("filter_mode".into(), value("--filter-mode")?)),
                "--high-contrast" => o.a11y.push(("high_contrast".into(), "true".into())),
                "--captions" => o.a11y.push(("sound_captions".into(), "true".into())),
                "--size" => {
                    let v = value("--size")?;
                    let (w, h) = v
                        .split_once('x')
                        .with_context(|| format!("--size « {v} » : forme attendue 1280x720"))?;
                    o.size = (w.parse()?, h.parse()?);
                }
                other => bail!(
                    "option « {other} » inconnue ; options : --assets, --lang, --screenshot, --screen, --size, --seconds, --text-scale, --high-contrast, --color-filter, --filter-mode, --captions"
                ),
            }
        }
        Ok(o)
    }
}

fn make_pong(options: &Options, audio: AudioEngine, persist: bool) -> Result<Pong> {
    let settings = persist.then(client::pong::PongSettings::default_path);
    let mut pong = Pong::new(&options.assets, audio, settings)?;
    if let Some(lang) = &options.lang {
        pong.set_language(lang)?;
    }
    if !options.a11y.is_empty() {
        let mut a = pong.settings.accessibility.clone();
        for (name, value) in &options.a11y {
            match name.as_str() {
                "text_scale" => a.text_scale = value.parse()?,
                "color_filter" => {
                    a.color_filter =
                        se_render::ColorFilter::from_name(value).map_err(anyhow::Error::msg)?;
                }
                "filter_mode" => {
                    a.color_filter_mode = match value.as_str() {
                        "correction" => se_render::ColorFilterMode::Correction,
                        "simulation" => se_render::ColorFilterMode::Simulation,
                        other => bail!("--filter-mode « {other} » : correction ou simulation"),
                    };
                }
                "high_contrast" => a.high_contrast = true,
                _ => a.sound_captions = true,
            }
        }
        pong.set_accessibility(a)?;
    }
    Ok(pong)
}

/// Rendu hors écran d'un écran donné (captures pour la doc et les rapports).
fn screenshot(options: &Options, path: &PathBuf) -> Result<()> {
    let mut pong = make_pong(options, AudioEngine::new_silent()?, false)?;
    let ui_size = Pong::ui_size(options.size);
    // Navigation simulée jusqu'à l'écran demandé, avec les vraies actions.
    let press = |pong: &mut Pong, key: &str| {
        pong.input
            .press(se_input::PhysicalInput::Key(key.to_owned()));
        pong.input.update();
        pong.frame(1.0 / 60.0, ui_size, None, false);
        pong.input
            .release(&se_input::PhysicalInput::Key(key.to_owned()));
        pong.input.update();
        pong.frame(1.0 / 60.0, ui_size, None, false);
    };
    pong.frame(0.0, ui_size, None, false);
    match options.screen.as_str() {
        "main" => press(&mut pong, "ArrowDown"),
        "options" => {
            press(&mut pong, "ArrowDown");
            press(&mut pong, "ArrowDown");
            press(&mut pong, "Enter");
            press(&mut pong, "ArrowLeft");
            press(&mut pong, "ArrowLeft");
            press(&mut pong, "ArrowLeft");
            press(&mut pong, "ArrowDown");
        }
        "game" | "pause" => {
            press(&mut pong, "Enter");
            for _ in 0..50 {
                pong.input
                    .press(se_input::PhysicalInput::Key("KeyW".into()));
                pong.input.update();
                pong.frame(1.0 / 60.0, ui_size, None, false);
            }
            if options.screen == "pause" {
                press(&mut pong, "Escape");
            }
        }
        "accessibility" => {
            pong.show(Screen::Accessibility { from_pause: false });
            press(&mut pong, "ArrowDown");
            press(&mut pong, "ArrowDown");
        }
        other => {
            bail!("écran « {other} » inconnu ; écrans : main, options, accessibility, game, pause")
        }
    }
    let mut renderer = OffscreenRenderer::new(options.size.0, options.size.1)?;
    renderer.sprites_mut().clear_color = client::pong::CLEAR_COLOR;
    renderer.sprites_mut().color_matrix = pong.color_matrix();
    let mut ui_renderer = UiRenderer::new(&options.assets);
    let sprites = pong.sprites(&mut renderer, &mut ui_renderer, options.size)?;
    let image = renderer.render(&Pong::camera(), &sprites)?;
    std::fs::write(path, image.to_png()?)?;
    println!("capture « {} » : écran {:?}", path.display(), pong.screen());
    Ok(())
}

struct App {
    options: Options,
    window: Option<Arc<Window>>,
    renderer: Option<WindowRenderer>,
    ui_renderer: UiRenderer,
    pong: Option<Pong>,
    gamepads: Gamepads,
    cursor: Option<Vec2>,
    cursor_moved: bool,
    click: bool,
    last_frame: Instant,
    started: Instant,
    error: Option<anyhow::Error>,
}

impl App {
    fn init(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let attrs = Window::default_attributes()
            .with_title("SimpleEngine — Pong")
            .with_inner_size(PhysicalSize::new(self.options.size.0, self.options.size.1));
        let window = Arc::new(event_loop.create_window(attrs)?);
        let mut renderer = WindowRenderer::new(window.clone())?;
        renderer.sprites_mut().clear_color = client::pong::CLEAR_COLOR;
        let audio = AudioEngine::new_or_silent()?;
        self.pong = Some(make_pong(&self.options, audio, true)?);
        self.window = Some(window);
        self.renderer = Some(renderer);
        println!(
            "manettes : {} ({} branchée(s))",
            if self.gamepads.available() {
                "actives"
            } else {
                "indisponibles"
            },
            self.gamepads.connected()
        );
        Ok(())
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let (Some(renderer), Some(pong)) = (&mut self.renderer, &mut self.pong) else {
            return Ok(());
        };
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f64().min(0.1);
        self.last_frame = now;
        self.gamepads.poll(&mut pong.input);
        pong.input.update();
        let size = renderer.size();
        let ui_size = Pong::ui_size(size);
        // La souris ne prend le focus que si elle a bougé (sinon elle volerait le focus du clavier).
        let pointer = self
            .cursor
            .filter(|_| self.cursor_moved || self.click)
            .map(|c| {
                pong.ui
                    .screen_to_ui(c, Vec2::new(size.0 as f32, size.1 as f32))
            });
        pong.frame(dt, ui_size, pointer, self.click);
        self.cursor_moved = false;
        self.click = false;
        if pong.wants_quit()
            || self
                .options
                .seconds
                .is_some_and(|s| self.started.elapsed().as_secs_f64() >= s)
        {
            event_loop.exit();
            return Ok(());
        }
        renderer.sprites_mut().color_matrix = pong.color_matrix();
        let sprites = pong.sprites(renderer, &mut self.ui_renderer, size)?;
        if let FrameStatus::Skipped = renderer.render(&Pong::camera(), &sprites)? {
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
            WindowEvent::Focused(false) => {
                if let Some(p) = &mut self.pong {
                    p.input.release_all();
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let Some(p) = &mut self.pong {
                    p.input.handle_key_event(&event);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = Some(Vec2::new(position.x as f32, position.y as f32));
                self.cursor_moved = true;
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
        pong: None,
        gamepads: Gamepads::new(),
        cursor: None,
        cursor_moved: false,
        click: false,
        last_frame: Instant::now(),
        started: Instant::now(),
        error: None,
    };
    event_loop.run_app(&mut app)?;
    if let Some(err) = app.error {
        return Err(err);
    }
    if let Some(pong) = &app.pong
        && pong.screen() == Screen::Main
    {
        println!("au revoir !");
    }
    Ok(())
}
