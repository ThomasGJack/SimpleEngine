//! Démo et banc d'essai des foules (phase 33) : N personnages animés par le chemin foule
//! (animation sur GPU, LOD, imposteurs, équipements fusionnés, amis), créés par l'outil MCP
//! `crowd_spawn_test` comme le ferait l'IA. Phase 81 (Cohue) : `--unique` crée par
//! `crowd_spawn_unique` des passants tous différents (apparence, tenue, taille, carrure)
//! qui se promènent avec la démarche `CrowdGait`. Phase 203 : `--stadium` remplit un stade de
//! N personnes et déclenche l'alarme ; comparer avec `--count 1` donne le prix de la foule.
//!
//! ```text
//! cargo run -p client --release --example crowd -- --count 1000
//! cargo run -p client --release --example crowd -- --count 1000 --bench 600
//! cargo run -p client --release --example crowd -- --count 1000 --offscreen --bench 100
//! cargo run -p client --release --example crowd -- --count 1000 --unique --bench 600
//! ```
//!
//! Options : `--count N` (défaut 1000), `--bench N` (mesure N images après 60 de chauffe,
//! écrit `crowd_bench.json` puis quitte), `--offscreen` (sans fenêtre), `--size 1280x720`,
//! `--friends N` (défaut 3), `--debug` (couleurs par niveau), `--vsync`,
//! `--out fichier.json`, `--png fichier.png` (hors écran : dernière image),
//! `--assets dossier`, `--unique` (phase 81 : foule de passants tous différents), `--stadium`.
//!
//! La fenêtre affiche les FPS et la répartition LOD dans son titre (et chaque seconde dans
//! la console). Échap ou fermer : quitter.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use client::view3d::{self, SceneModels};
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::{CrowdSettings, CrowdStats};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::{OffscreenRenderer, WindowRenderer};
use serde_json::json;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

/// Images de chauffe avant la mesure (chargement des modèles, compilation des shaders).
const WARMUP: u32 = 60;

struct Options {
    count: u32,
    friends: u32,
    bench: Option<u32>,
    offscreen: bool,
    size: (u32, u32),
    debug: bool,
    vsync: bool,
    out: PathBuf,
    png: Option<PathBuf>,
    assets: PathBuf,
    unique: bool,
    stadium: bool,
}

fn parse_options() -> Result<Options> {
    let mut options = Options {
        count: 1000,
        friends: 3,
        bench: None,
        offscreen: false,
        size: (1280, 720),
        debug: false,
        vsync: false,
        out: PathBuf::from("crowd_bench.json"),
        png: None,
        assets: PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets")),
        unique: false,
        stadium: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .with_context(|| format!("valeur manquante après « {arg} »"))
        };
        match arg.as_str() {
            "--count" => options.count = value()?.parse().context("--count : entier attendu")?,
            "--friends" => {
                options.friends = value()?.parse().context("--friends : entier attendu")?;
            }
            "--bench" => {
                options.bench = Some(value()?.parse().context("--bench : entier attendu")?);
            }
            "--size" => {
                let text = value()?;
                let (w, h) = text
                    .split_once('x')
                    .context("--size : format LARGEURxHAUTEUR attendu (ex. 1280x720)")?;
                options.size = (w.parse()?, h.parse()?);
            }
            "--out" => options.out = value()?.into(),
            "--png" => options.png = Some(value()?.into()),
            "--assets" => options.assets = value()?.into(),
            "--offscreen" => options.offscreen = true,
            "--debug" => options.debug = true,
            "--vsync" => options.vsync = true,
            "--unique" => options.unique = true,
            "--stadium" => options.stadium = true,
            other => bail!(
                "option « {other} » inconnue ; options : --count N, --bench N, --offscreen, \
                 --size LxH, --friends N, --debug, --vsync, --out f.json, --png f.png, --assets d, \
                 --unique, --stadium"
            ),
        }
    }
    Ok(options)
}

/// Crée la foule par les outils MCP (même chemin que l'IA).
fn spawn(engine: &mut Engine, options: &Options) -> Result<()> {
    if options.stadium {
        se_anim::install_anim(engine, &options.assets, true).map_err(anyhow::Error::msg)?;
        se_physics::install_physics3d(engine, se_physics::Physics3dConfig::default())?;
        se_nav::install_nav(engine)?;
        let config = se_gameplay::GameplayConfig::new(options.assets.join("resources"));
        se_gameplay::install(engine, config)?;
        call(engine, options, "crowd_venue", json!({ "kind": "stadium" }))?;
        call(
            engine,
            options,
            "crowd_fill",
            json!({ "count": options.count }),
        )?;
        call(engine, options, "crowd_alarm", json!({}))?;
        // Vue d'ensemble, au moment où tout le monde s'est mis en route.
        let view = json!({ "components": {
            "Transform3d": { "translation": [24.0, 20.0, 30.0] },
            "Camera3d": { "fov": 60.0, "far": 400.0, "target": [0.0, 0.0, -4.0] }
        }});
        call(engine, options, "create_entity", view)?;
        let sun = json!({ "components": {
            "DirectionalLight": { "direction": [-0.4, -1.0, -0.3], "intensity": 2.0 }
        }});
        call(engine, options, "create_entity", sun)?;
        engine.run_ticks(300);
        return Ok(());
    }
    if options.unique {
        se_anim::install_anim(engine, &options.assets, true).map_err(anyhow::Error::msg)?;
        let args = json!({ "count": options.count });
        return call(engine, options, "crowd_spawn_unique", args);
    }
    let args = json!({ "count": options.count, "friends": options.friends });
    call(engine, options, "crowd_spawn_test", args)
}

fn call(engine: &mut Engine, options: &Options, tool: &str, args: serde_json::Value) -> Result<()> {
    let mut history = CommandHistory::default();
    let mut run = RunState::default();
    let mut log = McpLog::default();
    let (request, rx) = McpRequest::new("crowd_example", tool, args);
    let mut ctx = ToolContext {
        engine,
        history: &mut history,
        run: &mut run,
        log: &mut log,
        assets_root: &options.assets,
        screenshot: None,
        asset_server: None,
    };
    handle_request(&mut ctx, request);
    let reply = rx
        .blocking_recv()
        .with_context(|| format!("pas de réponse de {tool}"))?
        .map_err(anyhow::Error::msg)?;
    if let Some(ToolContent::Text(text)) = reply.first() {
        println!("{text}");
    }
    Ok(())
}

fn models(options: &Options) -> SceneModels {
    let mut models = SceneModels::new(options.assets.clone());
    if options.debug {
        let settings = CrowdSettings {
            debug_colors: true,
            ..models.crowd.settings().clone()
        };
        models.crowd.set_settings(settings);
    }
    models
}

/// Mesures d'une série d'images.
#[derive(Default)]
struct Bench {
    frames: u32,
    cpu: Duration,
    total: Duration,
    worst: Duration,
}

impl Bench {
    fn add(&mut self, cpu: Duration, total: Duration) {
        self.frames += 1;
        self.cpu += cpu;
        self.total += total;
        self.worst = self.worst.max(total);
    }

    fn ms(d: Duration, n: u32) -> f64 {
        d.as_secs_f64() * 1000.0 / f64::from(n.max(1))
    }

    fn write(&self, options: &Options, adapter: &str, stats: &CrowdStats) -> Result<()> {
        let total_ms = Self::ms(self.total, self.frames);
        let report = json!({
            "version": 1,
            "adapter": adapter,
            "mode": if options.offscreen { "offscreen" } else { "window" },
            "size": [options.size.0, options.size.1],
            "characters": options.count,
            "unique": options.unique,
            "frames": self.frames,
            "cpu_ms_avg": Self::ms(self.cpu, self.frames),
            "frame_ms_avg": total_ms,
            "frame_ms_worst": self.worst.as_secs_f64() * 1000.0,
            "fps_avg": 1000.0 / total_ms.max(1e-6),
            "target_60fps_met": total_ms <= 1000.0 / 60.0,
            "crowd": stats,
        });
        let text = serde_json::to_string_pretty(&report)?;
        std::fs::write(&options.out, &text)
            .with_context(|| format!("écriture de {} impossible", options.out.display()))?;
        println!("{text}");
        println!(
            "\nRésultat : {:.2} ms par image (CPU {:.2} ms), {:.0} FPS — écrit dans {}",
            total_ms,
            Self::ms(self.cpu, self.frames),
            1000.0 / total_ms.max(1e-6),
            options.out.display()
        );
        Ok(())
    }
}

fn stats_line(engine: &Engine) -> String {
    engine
        .world
        .get_resource::<CrowdStats>()
        .map_or_else(String::new, |s| {
            format!(
                "LOD0 {} · LOD1 {} · LOD2 {} · imposteurs {} · amis {} · hors champ {} · {} appels",
                s.per_level[0],
                s.per_level[1],
                s.per_level[2],
                s.per_level[3],
                s.friends,
                s.culled,
                s.draw_calls
            )
        })
}

fn run_offscreen(mut engine: Engine, options: &Options) -> Result<()> {
    let (w, h) = options.size;
    let mut renderer = OffscreenRenderer::new(w, h).context("pas de GPU pour le rendu")?;
    let adapter = renderer.gpu().adapter_summary();
    println!("GPU : {adapter}");
    let mut models = models(options);
    let frames = options.bench.unwrap_or(100);
    let mut bench = Bench::default();
    let step = engine.step();
    for i in 0..WARMUP + frames {
        engine.advance(step);
        let begin = Instant::now();
        view3d::draw_offscreen(&mut renderer, options.size, &mut engine, &mut models)?;
        let cpu = begin.elapsed();
        renderer.gpu().wait_idle()?;
        if i >= WARMUP {
            bench.add(cpu, begin.elapsed());
        }
    }
    let stats = engine
        .world
        .get_resource::<CrowdStats>()
        .cloned()
        .unwrap_or_default();
    println!("{}", stats_line(&engine));
    if let Some(png) = &options.png {
        let image = view3d::render_offscreen(
            &mut renderer,
            options.size,
            &mut engine,
            &mut models,
            (None, None),
        )?;
        std::fs::write(png, image.to_png()?)?;
        println!("image : {}", png.display());
    }
    bench.write(options, &adapter, &stats)
}

struct App {
    options: Options,
    engine: Engine,
    models: SceneModels,
    window: Option<Arc<Window>>,
    renderer: Option<WindowRenderer>,
    last_frame: Instant,
    second: (Instant, u32),
    frame_index: u32,
    bench: Bench,
    adapter: String,
    error: Option<anyhow::Error>,
}

impl App {
    fn init(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let attributes = Window::default_attributes()
            .with_title("SimpleEngine — foule")
            .with_inner_size(PhysicalSize::new(self.options.size.0, self.options.size.1));
        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .context("création de la fenêtre impossible")?,
        );
        let mut renderer = WindowRenderer::new(window.clone())?;
        renderer.set_vsync(self.options.vsync && self.options.bench.is_none());
        self.adapter = renderer.gpu().adapter_summary();
        println!("GPU : {}", self.adapter);
        self.window = Some(window);
        self.renderer = Some(renderer);
        self.last_frame = Instant::now();
        Ok(())
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let now = Instant::now();
        let elapsed = (now - self.last_frame).min(Duration::from_millis(250));
        self.engine.advance(elapsed);
        self.last_frame = now;
        let Some(renderer) = &mut self.renderer else {
            return Ok(());
        };
        let alpha = self.engine.alpha();
        let begin = Instant::now();
        view3d::render_window(
            renderer,
            &mut self.engine.world,
            &self.engine.registry,
            alpha,
            &mut self.models,
            elapsed.as_secs_f32(),
        )?;
        let cpu = begin.elapsed();
        if let Some(frames) = self.options.bench {
            renderer.gpu().wait_idle()?;
            self.frame_index += 1;
            if self.frame_index > WARMUP {
                self.bench.add(cpu, begin.elapsed());
            }
            if self.bench.frames >= frames {
                let stats = self
                    .engine
                    .world
                    .get_resource::<CrowdStats>()
                    .cloned()
                    .unwrap_or_default();
                self.bench.write(&self.options, &self.adapter, &stats)?;
                event_loop.exit();
            }
        }
        self.second.1 += 1;
        let elapsed = self.second.0.elapsed();
        if elapsed >= Duration::from_secs(1) {
            let fps = f64::from(self.second.1) / elapsed.as_secs_f64();
            let line = format!(
                "{} personnages · {fps:.0} FPS · {}",
                self.options.count,
                stats_line(&self.engine)
            );
            println!("{line}");
            if let Some(window) = &self.window {
                window.set_title(&format!("SimpleEngine — foule — {line}"));
            }
            self.second = (Instant::now(), 0);
        }
        Ok(())
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none()
            && let Err(err) = self.init(event_loop)
        {
            self.error = Some(err);
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested
            | WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(KeyCode::Escape),
                        state: ElementState::Pressed,
                        ..
                    },
                ..
            } => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.resize(size.width, size.height);
                }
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

fn main() -> Result<()> {
    let options = parse_options()?;
    let mut engine = Engine::new(20.0)?;
    spawn(&mut engine, &options)?;
    if options.offscreen {
        return run_offscreen(engine, &options);
    }
    let event_loop = EventLoop::new().context("création de la boucle d'événements impossible")?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let now = Instant::now();
    let mut app = App {
        models: models(&options),
        options,
        engine,
        window: None,
        renderer: None,
        last_frame: now,
        second: (now, 0),
        frame_index: 0,
        bench: Bench::default(),
        adapter: String::new(),
        error: None,
    };
    event_loop.run_app(&mut app)?;
    if let Some(err) = app.error.take() {
        return Err(err);
    }
    Ok(())
}
