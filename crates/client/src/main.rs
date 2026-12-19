//! Client SimpleEngine (phase 2) : charge une scène et l'affiche, ou la fait tourner sans
//! fenêtre.
//!
//! ```text
//! cargo run -p client [-- <scene.sescene>] [options]
//!
//!   --headless        sans fenêtre ni GPU (serveur, tests, IA)
//!   --ticks N         s'arrête après N ticks logiques
//!   --fast            headless : enchaîne les ticks sans attendre le temps réel
//!   --tick-rate HZ    fréquence logique (défaut 20)
//!   --save FICHIER    sauvegarde la scène en sortant
//!   --demo-spin       fait tourner la scène (montre l'interpolation)
//!   --seconds N       ferme la fenêtre après N secondes
//!   --filter nearest|linear, --no-vsync, --assets DOSSIER
//!   --scripts DOSSIER scripts Luau (défaut : <assets>/scripts s'il existe), rechargés à chaud
//! ```
//!
//! Touches : `F` nearest↔linear, flèches/ZQSD caméra, molette zoom, `V` vsync, `Échap` quitte.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use client::demo::spin_scene;
use client::view::{SceneTextures, collect_sprites, find_asset_root, sprite_bounds};
use glam::Vec2;
use se_core::{DEFAULT_TICK_RATE, ENGINE_NAME, Engine, HeadlessOptions, run_headless};
use se_render::{Camera2d, FrameStatus, TextureFilter, WindowRenderer};
use se_script::{ScriptHost, register_script_component, run_scripts};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, KeyEvent, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

const OPTIONS_LIST: &str = "--headless, --ticks, --fast, --tick-rate, --save, --demo-spin, \
                            --seconds, --filter, --no-vsync, --assets, --scripts";

struct Options {
    scene: PathBuf,
    assets: Option<PathBuf>,
    headless: bool,
    ticks: Option<u64>,
    fast: bool,
    tick_rate: f64,
    save: Option<PathBuf>,
    demo_spin: bool,
    seconds: Option<f64>,
    filter: TextureFilter,
    vsync: bool,
    scripts: Option<PathBuf>,
}

fn parse_number<T: std::str::FromStr>(flag: &str, value: Option<String>) -> Result<T> {
    let value = value.with_context(|| format!("{flag} attend un nombre"))?;
    value
        .parse()
        .map_err(|_| anyhow::anyhow!("{flag} : « {value} » n'est pas un nombre valide"))
}

impl Options {
    fn parse() -> Result<Self> {
        let mut options = Self {
            scene: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/scenes/sprites_1000.sescene"),
            assets: None,
            headless: false,
            ticks: None,
            fast: false,
            tick_rate: DEFAULT_TICK_RATE,
            save: None,
            demo_spin: false,
            seconds: None,
            filter: TextureFilter::Nearest,
            vsync: true,
            scripts: None,
        };
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--headless" => options.headless = true,
                "--ticks" => options.ticks = Some(parse_number("--ticks", args.next())?),
                "--fast" => options.fast = true,
                "--tick-rate" => options.tick_rate = parse_number("--tick-rate", args.next())?,
                "--save" => {
                    options.save = Some(args.next().context("--save attend un fichier")?.into());
                }
                "--demo-spin" => options.demo_spin = true,
                "--seconds" => options.seconds = Some(parse_number("--seconds", args.next())?),
                "--filter" => {
                    options.filter = args
                        .next()
                        .context("--filter attend nearest ou linear")?
                        .parse()?;
                }
                "--no-vsync" => options.vsync = false,
                "--assets" => {
                    options.assets =
                        Some(args.next().context("--assets attend un dossier")?.into());
                }
                "--scripts" => {
                    options.scripts =
                        Some(args.next().context("--scripts attend un dossier")?.into());
                }
                other if other.starts_with("--") => {
                    bail!("option « {other} » inconnue ; options : {OPTIONS_LIST}")
                }
                path => options.scene = PathBuf::from(path),
            }
        }
        Ok(options)
    }
}

fn build_engine(options: &Options) -> Result<Engine> {
    let mut engine = Engine::new(options.tick_rate)?;
    if options.demo_spin {
        engine.add_fixed_systems(spin_scene);
    }
    register_script_component(&mut engine.registry)?;
    let scripts = options.scripts.clone().or_else(|| {
        let asset_root = options
            .assets
            .clone()
            .unwrap_or_else(|| find_asset_root(&options.scene));
        Some(asset_root.join("scripts")).filter(|d| d.is_dir())
    });
    if let Some(dir) = scripts {
        let mut host = ScriptHost::new(dir.clone(), engine.registry.clone())?;
        host.watch()?;
        println!(
            "scripts : « {} » (rechargement à chaud actif)",
            dir.display()
        );
        engine.world.insert_non_send(host);
        engine.add_fixed_systems(run_scripts);
    }
    let count = engine.load_scene(&options.scene)?;
    println!(
        "{ENGINE_NAME} {} — scène « {} » chargée : {count} entités, logique à {} Hz",
        se_core::ENGINE_VERSION,
        options.scene.display(),
        options.tick_rate
    );
    Ok(engine)
}

fn save_if_asked(engine: &mut Engine, save: Option<&Path>) -> Result<()> {
    if let Some(path) = save {
        engine.save_scene(path)?;
        println!("scène sauvegardée dans « {} »", path.display());
    }
    Ok(())
}

fn run_without_window(options: &Options) -> Result<()> {
    let mut engine = build_engine(options)?;
    if options.ticks.is_none() {
        println!("headless sans limite de ticks : Ctrl+C pour arrêter");
    }
    let report = run_headless(
        &mut engine,
        HeadlessOptions {
            max_ticks: options.ticks,
            fast: options.fast,
        },
    );
    print_script_logs(&engine, &mut 0);
    save_if_asked(&mut engine, options.save.as_deref())?;
    let seconds = report.elapsed.as_secs_f64();
    println!(
        "headless : {} ticks en {seconds:.2} s ({:.1} ticks/s), arrêt propre",
        report.ticks,
        report.ticks as f64 / seconds.max(1e-9)
    );
    Ok(())
}

struct App {
    options: Options,
    engine: Engine,
    textures: SceneTextures,
    window: Option<Arc<Window>>,
    renderer: Option<WindowRenderer>,
    camera: Camera2d,
    camera_fitted: bool,
    last_frame: Instant,
    started: Instant,
    fps_window: Instant,
    fps_frames: u32,
    fps: f64,
    total_frames: u64,
    sprite_count: usize,
    log_seq: u64,
    error: Option<anyhow::Error>,
}

/// Affiche les nouveaux messages des scripts (erreurs avec fichier et ligne).
fn print_script_logs(engine: &Engine, seq: &mut u64) {
    if let Some(host) = engine.world.get_non_send::<ScriptHost>() {
        for log in host.logs.since(*seq) {
            println!("{log}");
            *seq = log.seq;
        }
    }
}

impl App {
    fn new(options: Options, engine: Engine) -> Self {
        let asset_root = options
            .assets
            .clone()
            .unwrap_or_else(|| find_asset_root(&options.scene));
        let now = Instant::now();
        Self {
            options,
            engine,
            textures: SceneTextures::new(asset_root),
            window: None,
            renderer: None,
            camera: Camera2d::default(),
            camera_fitted: false,
            last_frame: now,
            started: now,
            fps_window: now,
            fps_frames: 0,
            fps: 0.0,
            total_frames: 0,
            sprite_count: 0,
            log_seq: 0,
            error: None,
        }
    }

    fn init(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let attributes = Window::default_attributes()
            .with_title(format!("{ENGINE_NAME} — client"))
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
        println!("GPU : {}", renderer.gpu().adapter_summary());
        self.window = Some(window);
        self.renderer = Some(renderer);
        let now = Instant::now();
        self.started = now;
        self.last_frame = now;
        self.fps_window = now;
        Ok(())
    }

    fn update_title(&self) {
        if let (Some(window), Some(renderer)) = (&self.window, &self.renderer) {
            window.set_title(&format!(
                "{ENGINE_NAME} — {} | {} sprites | {:.0} FPS | tick {} | filtrage : {}",
                self.options
                    .scene
                    .file_name()
                    .map(|n| n.to_string_lossy())
                    .unwrap_or_default(),
                self.sprite_count,
                self.fps,
                self.engine.tick_count(),
                renderer.sprites().default_filter(),
            ));
        }
    }

    fn on_key(&mut self, event_loop: &ActiveEventLoop, key: &Key) {
        let step = self.camera.view_height * 0.05;
        match key {
            Key::Named(NamedKey::Escape) => event_loop.exit(),
            Key::Named(NamedKey::ArrowLeft) => self.camera.position.x -= step,
            Key::Named(NamedKey::ArrowRight) => self.camera.position.x += step,
            Key::Named(NamedKey::ArrowUp) => self.camera.position.y += step,
            Key::Named(NamedKey::ArrowDown) => self.camera.position.y -= step,
            Key::Character(c) => match c.to_lowercase().as_str() {
                "f" => {
                    if let Some(renderer) = &mut self.renderer {
                        let next = renderer.sprites().default_filter().toggled();
                        renderer.sprites_mut().set_default_filter(next);
                        println!("filtrage : {next}");
                    }
                    self.update_title();
                }
                "v" => {
                    self.options.vsync = !self.options.vsync;
                    if let Some(renderer) = &mut self.renderer {
                        renderer.set_vsync(self.options.vsync);
                    }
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

    fn zoom(&mut self, factor: f32) {
        self.camera.view_height = (self.camera.view_height * factor).clamp(0.5, 1000.0);
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let now = Instant::now();
        // Une image très longue (fenêtre déplacée…) ne doit pas déclencher un rattrapage énorme.
        let elapsed = (now - self.last_frame).min(Duration::from_millis(250));
        self.last_frame = now;
        self.engine.advance(elapsed);
        print_script_logs(&self.engine, &mut self.log_seq);

        let Some(renderer) = &mut self.renderer else {
            return Ok(());
        };
        let alpha = self.engine.alpha();
        let mut load = |path: &Path| renderer.load_png_file(path);
        let sprites = collect_sprites(
            &mut self.engine.world,
            &self.engine.registry,
            alpha,
            &mut self.textures,
            &mut load,
        )?;
        self.sprite_count = sprites.len();
        if !self.camera_fitted {
            if let Some((min, max)) = sprite_bounds(&sprites) {
                let size = (max - min).max(Vec2::splat(1.0));
                let aspect = {
                    let (w, h) = renderer.size();
                    w.max(1) as f32 / h.max(1) as f32
                };
                self.camera = Camera2d::new((min + max) * 0.5, (size.y.max(size.x / aspect)) * 1.1);
            }
            self.camera_fitted = true;
        }
        if renderer.render(&self.camera, &sprites)? == FrameStatus::Presented {
            self.total_frames += 1;
            self.fps_frames += 1;
            let window = self.fps_window.elapsed();
            if window >= Duration::from_secs(1) {
                self.fps = f64::from(self.fps_frames) / window.as_secs_f64();
                self.fps_frames = 0;
                self.fps_window = Instant::now();
                println!("{:.1} FPS — tick {}", self.fps, self.engine.tick_count());
                self.update_title();
            }
        }
        if self
            .options
            .seconds
            .is_some_and(|limit| self.started.elapsed().as_secs_f64() >= limit)
            || self
                .options
                .ticks
                .is_some_and(|max| self.engine.tick_count() >= max)
        {
            event_loop.exit();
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

fn run_with_window(options: Options) -> Result<()> {
    let engine = build_engine(&options)?;
    let event_loop = EventLoop::new().context("création de la boucle d'événements impossible")?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App::new(options, engine);
    event_loop.run_app(&mut app)?;
    if let Some(err) = app.error.take() {
        return Err(err);
    }
    let save = app.options.save.clone();
    save_if_asked(&mut app.engine, save.as_deref())?;
    let seconds = app.started.elapsed().as_secs_f64();
    println!(
        "bilan : {} images en {seconds:.1} s, moyenne {:.1} FPS, {} ticks, {} sprites, {} textures",
        app.total_frames,
        app.total_frames as f64 / seconds.max(1e-6),
        app.engine.tick_count(),
        app.sprite_count,
        app.textures.len()
    );
    Ok(())
}

fn main() -> Result<()> {
    let options = Options::parse()?;
    if options.headless {
        run_without_window(&options)
    } else {
        run_with_window(options)
    }
}
