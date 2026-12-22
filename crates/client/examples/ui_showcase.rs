//! Phase 56 — vitrine de l'UI en jeu : les 17 écrans `.seui` de `assets/ui/` (thème Forge Doux)
//! par-dessus un petit village, au clavier, à la souris ou à la manette.
//!
//! ```text
//! cargo run -p client --example ui_showcase                    # fenêtre, menu principal
//! cargo run -p client --example ui_showcase -- --screen hud    # démarre sur le HUD
//! cargo run -p client --example ui_showcase -- --screenshots docs/ui/moteur   # une capture par écran
//! cargo run --release -p client --example ui_showcase -- --measure 600            # coût GPU de chaque écran
//! ```
//!
//! Sur le HUD : I inventaire, M carte, P téléphone, T chat, R roue d'actions, K écran de mort,
//! Échap / Start pause. Partout : flèches / croix / stick, Entrée / A, Échap / B.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use bevy_ecs::world::World;
use client::game_ui::GameUi;
use glam::Vec2;
use se_ecs::{ComponentRegistry, Name};
use se_render::{Camera2d, FrameStatus, OffscreenRenderer, Sprite, TextureId, WindowRenderer};
use se_ui::{FlowEvent, TextureLoader, UiFlow, hex};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

/// Écran de fond de chaque superposition pour les captures.
const SHOTS: &[(&str, &[&str])] = &[
    ("main", &["main"]),
    ("servers", &["main", "servers"]),
    ("loading", &["loading"]),
    ("hud", &["hud"]),
    ("pause", &["hud", "pause"]),
    ("options.graphics", &["options.graphics"]),
    ("options.audio", &["options.audio"]),
    ("options.controls", &["options.controls"]),
    ("options.accessibility", &["options.accessibility"]),
    ("inventory", &["hud", "inventory"]),
    ("chat", &["hud", "chat"]),
    ("radial", &["hud", "radial"]),
    ("map", &["hud", "map"]),
    ("phone", &["hud", "phone"]),
    ("dialogue", &["hud", "dialogue"]),
    ("shop", &["hud", "shop"]),
    ("death", &["hud", "death"]),
];

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

/// Joueur de démonstration : les barres du HUD sont liées à `Joueur.Data.*`.
fn demo_world() -> (World, ComponentRegistry) {
    let mut world = World::new();
    let registry = ComponentRegistry::with_base_components();
    let mut e = world.spawn(Name("Joueur".into()));
    let _ = registry.insert(
        &mut e,
        "Data",
        serde_json::json!({"health": 72, "energy": 45, "hunger": 60, "thirst": 80,
                           "money": "1 284 €", "weight": 27.4}),
    );
    (world, registry)
}

/// Village stylisé (herbe, routes, maisons, lac) : décor des captures, en pixels virtuels 1280 × 720.
fn backdrop(white: TextureId, disc: TextureId) -> Vec<Sprite> {
    let rect = |x: f32, y: f32, w: f32, h: f32, c: u32| {
        let mut s = Sprite::new(
            white,
            Vec2::new(x + w * 0.5 - 640.0, 360.0 - (y + h * 0.5)),
            Vec2::new(w, h),
        );
        s.color = hex(c, 1.0);
        s
    };
    let blob = |x: f32, y: f32, w: f32, h: f32, c: u32| {
        let mut s = Sprite::new(disc, Vec2::new(x - 640.0, 360.0 - y), Vec2::new(w, h));
        s.color = hex(c, 1.0);
        s
    };
    let mut v = vec![
        rect(0.0, 0.0, 1280.0, 720.0, 0x3f_7a_44),
        rect(0.0, 330.0, 1280.0, 46.0, 0xc9_a4_6a),
        rect(610.0, 0.0, 46.0, 720.0, 0xc9_a4_6a),
        blob(990.0, 450.0, 260.0, 140.0, 0x5b_9b_d5),
        blob(990.0, 450.0, 240.0, 124.0, 0x3d_7f_a8),
        rect(330.0, 230.0, 150.0, 110.0, 0xa8_4a_3a),
        rect(330.0, 230.0, 150.0, 55.0, 0xc0_5a_44),
        rect(760.0, 250.0, 130.0, 100.0, 0x7a_4f_35),
        rect(760.0, 250.0, 130.0, 50.0, 0x96_63_45),
        rect(540.0, 440.0, 170.0, 110.0, 0xa8_4a_3a),
        rect(540.0, 440.0, 170.0, 40.0, 0xc0_5a_44),
    ];
    for (x, y) in [
        (440.0, 110.0),
        (1005.0, 145.0),
        (1065.0, 525.0),
        (1160.0, 580.0),
        (145.0, 505.0),
        (580.0, 60.0),
        (720.0, 630.0),
    ] {
        v.push(blob(x, y, 52.0, 52.0, 0x2a_5e_33));
    }
    for (x, y, c) in [
        (642.0, 374.0, 0x3b_82_e0),
        (532.0, 357.0, 0xe0_6a_1a),
        (712.0, 342.0, 0x8e_44_ad),
    ] {
        v.push(blob(x, y, 24.0, 24.0, 0xff_ff_ff));
        v.push(blob(x, y, 19.0, 19.0, c));
    }
    v
}

struct Decor {
    white: TextureId,
    disc: TextureId,
}

impl Decor {
    fn new(loader: &mut dyn TextureLoader) -> Result<Self> {
        let white = loader.load_texture(&se_render::ImageData::from_rgba(1, 1, vec![255; 4])?)?;
        let n = 64u32;
        let mut px = Vec::with_capacity((n * n * 4) as usize);
        for y in 0..n {
            for x in 0..n {
                let d = ((x as f32 + 0.5 - n as f32 / 2.0).hypot(y as f32 + 0.5 - n as f32 / 2.0))
                    / (n as f32 / 2.0);
                let a = ((1.0 - d) * n as f32 / 2.0).clamp(0.0, 1.0);
                px.extend_from_slice(&[255, 255, 255, (a * 255.0) as u8]);
            }
        }
        let disc = loader.load_texture(&se_render::ImageData::from_rgba(n, n, px)?)?;
        Ok(Self { white, disc })
    }
}

fn camera() -> Camera2d {
    Camera2d::new(Vec2::ZERO, 720.0)
}

fn open_stack(world: &mut World, stack: &[&str]) -> Result<()> {
    let flow = world
        .get_non_send_mut::<UiFlow>()
        .context("aucun écran d'UI chargé")?;
    let mut flow = flow;
    flow.reset(stack[0])?;
    for s in &stack[1..] {
        flow.open(s)?;
    }
    Ok(())
}

fn screenshots(dir: &Path, size: (u32, u32), only: Option<&str>) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let (mut world, registry) = demo_world();
    let (ui, messages) = GameUi::load(&mut world, &assets(), None);
    for m in messages {
        println!("{m}");
    }
    let mut ui = ui.context("assets/ui introuvable")?;
    let mut renderer = OffscreenRenderer::new(size.0, size.1)?;
    renderer.sprites_mut().clear_color = [0.0, 0.0, 0.0, 1.0];
    let decor = Decor::new(&mut renderer)?;
    for (name, stack) in SHOTS {
        if only.is_some_and(|o| o != *name) {
            continue;
        }
        open_stack(&mut world, stack)?;
        ui.frame(&mut world, &registry, size, None, false);
        ui.frame(&mut world, &registry, size, None, false);
        let mut sprites = backdrop(decor.white, decor.disc);
        sprites.extend(ui.sprites(&world, &mut renderer, &camera(), size)?);
        let image = renderer.render(&camera(), &sprites)?;
        let path = dir.join(format!("{name}.png"));
        std::fs::write(&path, image.to_png()?)?;
        println!("capture « {} »", path.display());
    }
    Ok(())
}

/// Temps GPU médian (ms) de `frames` images de `sprites`.
fn gpu_median(renderer: &mut OffscreenRenderer, sprites: &[Sprite], frames: usize) -> Result<f64> {
    let mut times = Vec::with_capacity(frames);
    // Les premières images chargent les pipelines et les textures.
    for frame in 0..frames + 10 {
        renderer.render(&camera(), sprites)?;
        if let Some(ms) = renderer.gpu_frame_ms().filter(|_| frame >= 10) {
            times.push(ms);
        }
    }
    times.sort_by(f64::total_cmp);
    times
        .get(times.len() / 2)
        .copied()
        .context("aucun temps GPU mesuré : cet adaptateur ne sait pas horodater ses passes")
}

/// Coût GPU de l'interface seule, écran par écran, en 1080p : l'image avec l'écran moins la même
/// image sans lui (phase 144, critère : moins de 1 ms).
fn measure(frames: usize, only: Option<&str>) -> Result<()> {
    const SIZE: (u32, u32) = (1920, 1080);
    const LIMIT_MS: f64 = 1.0;
    let (mut world, registry) = demo_world();
    let (ui, _) = GameUi::load(&mut world, &assets(), None);
    let mut ui = ui.context("assets/ui introuvable")?;
    let mut renderer = OffscreenRenderer::new(SIZE.0, SIZE.1)?;
    let decor = Decor::new(&mut renderer)?;
    let scene = backdrop(decor.white, decor.disc);
    let empty = gpu_median(&mut renderer, &scene, frames)?;
    println!(
        "décor seul : {empty:.3} ms GPU ({frames} images, {} × {})",
        SIZE.0, SIZE.1
    );
    let mut worst = (0.0f64, "");
    for (name, stack) in SHOTS {
        if only.is_some_and(|o| o != *name) {
            continue;
        }
        open_stack(&mut world, stack)?;
        ui.frame(&mut world, &registry, SIZE, None, false);
        ui.frame(&mut world, &registry, SIZE, None, false);
        let mut sprites = scene.clone();
        sprites.extend(ui.sprites(&world, &mut renderer, &camera(), SIZE)?);
        let cost = gpu_median(&mut renderer, &sprites, frames)? - empty;
        println!("{name} : {cost:.3} ms GPU");
        if cost > worst.0 {
            worst = (cost, name);
        }
    }
    let verdict = if worst.0 < LIMIT_MS {
        "tenu"
    } else {
        "DÉPASSÉ"
    };
    println!(
        "le plus cher : « {} », {:.3} ms ; seuil de {LIMIT_MS} ms {verdict}",
        worst.1, worst.0
    );
    Ok(())
}

struct App {
    start: String,
    window: Option<Arc<Window>>,
    renderer: Option<WindowRenderer>,
    decor: Option<Decor>,
    world: World,
    registry: ComponentRegistry,
    ui: Option<GameUi>,
    cursor: Option<Vec2>,
    cursor_moved: bool,
    click: bool,
    error: Option<anyhow::Error>,
}

impl App {
    fn init(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let window = Arc::new(
            event_loop.create_window(
                Window::default_attributes()
                    .with_title("SimpleEngine — UI en jeu (Forge Doux)")
                    .with_inner_size(PhysicalSize::new(1280, 720)),
            )?,
        );
        let mut renderer = WindowRenderer::new(window.clone())?;
        self.decor = Some(Decor::new(&mut renderer)?);
        let (ui, messages) = GameUi::load(&mut self.world, &assets(), Some(&self.start));
        for m in messages {
            println!("{m}");
        }
        self.ui = Some(ui.context("assets/ui introuvable")?);
        self.window = Some(window);
        self.renderer = Some(renderer);
        Ok(())
    }

    fn hotkey(&mut self, key: &Key) {
        let Some(mut flow) = self.world.get_non_send_mut::<UiFlow>() else {
            return;
        };
        if flow.current() != Some("hud") {
            return;
        }
        let screen = match key {
            Key::Character(c) => match c.to_lowercase().as_str() {
                "i" => "inventory",
                "m" => "map",
                "p" => "phone",
                "t" => "chat",
                "r" => "radial",
                "k" => "death",
                "b" => "shop",
                "e" => "dialogue",
                _ => return,
            },
            _ => return,
        };
        if let Err(e) = flow.open(screen) {
            println!("{e}");
        }
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let (Some(renderer), Some(ui), Some(decor)) =
            (&mut self.renderer, &mut self.ui, &self.decor)
        else {
            return Ok(());
        };
        let size = renderer.size();
        let pointer = self.cursor.filter(|_| self.cursor_moved || self.click);
        for event in ui.frame(&mut self.world, &self.registry, size, pointer, self.click) {
            match event {
                FlowEvent::Action { action, .. } if action == "quit" => event_loop.exit(),
                FlowEvent::Action { action, .. } if action == "play" => {
                    let _ = open_stack(&mut self.world, &["hud"]);
                }
                FlowEvent::Action { action, .. } if action == "back" => event_loop.exit(),
                FlowEvent::Action { action, .. } if action.starts_with("respawn") => {
                    let _ = open_stack(&mut self.world, &["hud"]);
                }
                _ => {}
            }
        }
        for m in ui.messages.drain(..) {
            println!("{m}");
        }
        self.cursor_moved = false;
        self.click = false;
        let mut sprites = backdrop(decor.white, decor.disc);
        sprites.extend(ui.sprites(&self.world, renderer, &camera(), size)?);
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
            WindowEvent::Resized(s) => {
                if let Some(r) = &mut self.renderer {
                    r.resize(s.width, s.height);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed && !event.repeat {
                    self.hotkey(&event.logical_key);
                }
                if let Some(ui) = &mut self.ui {
                    ui.handle_key_event(&event);
                }
                if event.logical_key == Key::Named(NamedKey::F12) {
                    event_loop.exit();
                }
            }
            WindowEvent::Focused(false) => {
                if let Some(ui) = &mut self.ui {
                    ui.release_all();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = Some(Vec2::new(position.x as f32, position.y as f32));
                self.cursor_moved = true;
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => self.click = true,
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
    let mut args = std::env::args().skip(1);
    let mut start = "main".to_owned();
    let mut shots: Option<PathBuf> = None;
    let mut only = None;
    let mut frames = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--screen" => start = args.next().context("--screen attend un nom d'écran")?,
            "--screenshots" => {
                shots = Some(PathBuf::from(
                    args.next().context("--screenshots attend un dossier")?,
                ))
            }
            "--measure" => {
                let value = args.next().context("--measure attend un nombre d'images")?;
                frames = Some(
                    value
                        .parse::<usize>()
                        .context("--measure : entier attendu")?,
                );
            }
            "--only" => only = Some(args.next().context("--only attend un nom d'écran")?),
            other => {
                bail!(
                    "option « {other} » inconnue ; options : --screen, --screenshots, --measure, --only"
                )
            }
        }
    }
    if let Some(dir) = shots {
        return screenshots(&dir, (1280, 720), only.as_deref());
    }
    if let Some(frames) = frames {
        return measure(frames.max(1), only.as_deref());
    }
    let (world, registry) = demo_world();
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App {
        start,
        window: None,
        renderer: None,
        decor: None,
        world,
        registry,
        ui: None,
        cursor: None,
        cursor_moved: false,
        click: false,
        error: None,
    };
    event_loop.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}
