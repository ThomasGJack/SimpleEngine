//! Banc d'essai de la phase 25 : N sprites animés (défaut 100 000) éclairés par des
//! lumières 2D, dans une fenêtre, sans vsync.
//!
//! `cargo run -p se_render2d --release --example bench2d -- [--sprites N] [--lights N]
//!  [--no-lighting] [--seconds S] [--width L --height H]`
//!
//! Affiche les FPS dans le titre et, à la fin (`--seconds`), une ligne de résultat :
//! `RÉSULTAT sprites=… lumières=… fps_moyen=… image_ms_p95=…`.

#![allow(clippy::cast_precision_loss)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use glam::Vec2;
use se_render::{Camera2d, ImageData, TextureFilter, WindowRenderer};
use se_render2d::{Frame2d, Light2d, Renderer2d, Sprite2d};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

struct Options {
    sprites: usize,
    lights: usize,
    lighting: bool,
    seconds: Option<f64>,
    size: (u32, u32),
}

impl Options {
    fn parse() -> Result<Self> {
        let mut o = Self {
            sprites: 100_000,
            lights: 16,
            lighting: true,
            seconds: None,
            size: (1280, 720),
        };
        let mut args = std::env::args().skip(1);
        while let Some(a) = args.next() {
            let mut num = |name: &str| -> Result<f64> {
                args.next()
                    .and_then(|v| v.parse().ok())
                    .with_context(|| format!("{name} attend un nombre"))
            };
            match a.as_str() {
                "--sprites" => o.sprites = num("--sprites")? as usize,
                "--lights" => o.lights = num("--lights")? as usize,
                "--no-lighting" => o.lighting = false,
                "--seconds" => o.seconds = Some(num("--seconds")?),
                "--width" => o.size.0 = num("--width")? as u32,
                "--height" => o.size.1 = num("--height")? as u32,
                other => anyhow::bail!(
                    "option « {other} » inconnue ; options : --sprites, --lights, --no-lighting, --seconds, --width, --height"
                ),
            }
        }
        Ok(o)
    }
}

/// Petite texture 8×8 (pièce dorée) + sa normal map en dôme.
fn coin_textures() -> Result<(ImageData, ImageData)> {
    let mut color = Vec::new();
    let mut normal = Vec::new();
    for y in 0..8 {
        for x in 0..8 {
            let (dx, dy) = (x as f32 - 3.5, y as f32 - 3.5);
            let r2 = (dx * dx + dy * dy) / 16.0;
            if r2 <= 1.0 {
                color.extend_from_slice(&[240, 190, 70, 255]);
                let nz = (1.0 - r2).sqrt();
                let enc = |v: f32| ((v * 0.5 + 0.5) * 255.0) as u8;
                normal.extend_from_slice(&[enc(dx / 4.0), enc(-dy / 4.0), enc(nz), 255]);
            } else {
                color.extend_from_slice(&[0, 0, 0, 0]);
                normal.extend_from_slice(&[128, 128, 255, 0]);
            }
        }
    }
    Ok((
        ImageData::from_rgba(8, 8, color)?,
        ImageData::from_rgba(8, 8, normal)?,
    ))
}

struct Bench {
    options: Options,
    window: Option<Arc<Window>>,
    renderer: Option<(WindowRenderer, Renderer2d)>,
    sprites: Vec<Sprite2d>,
    base: Vec<Vec2>,
    lights: Vec<Light2d>,
    camera: Camera2d,
    started: Instant,
    frame_times: Vec<f64>,
    last: Instant,
    title_at: Instant,
    error: Option<anyhow::Error>,
}

impl Bench {
    fn init(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let window = Arc::new(
            event_loop.create_window(
                Window::default_attributes()
                    .with_title("SimpleEngine — bench 2D")
                    .with_inner_size(PhysicalSize::new(self.options.size.0, self.options.size.1)),
            )?,
        );
        let mut renderer = WindowRenderer::new(window.clone())?;
        renderer.set_vsync(false);
        let mut r2d = Renderer2d::new(renderer.gpu(), renderer.format());
        r2d.set_default_filter(TextureFilter::Nearest);
        let (color, normal) = coin_textures()?;
        let texture = r2d.load_texture(renderer.gpu(), &color)?;
        let normal = r2d.load_normal_map(renderer.gpu(), &normal)?;
        // Grille de sprites remplissant la vue : ~ 316 × 316 pour 100 000.
        let side = (self.options.sprites as f32).sqrt().ceil() as usize;
        let spacing = 0.25;
        let half = side as f32 * spacing * 0.5;
        self.camera = Camera2d::new(Vec2::ZERO, side as f32 * spacing);
        for i in 0..self.options.sprites {
            let p = Vec2::new(
                (i % side) as f32 * spacing - half,
                (i / side) as f32 * spacing - half,
            );
            self.base.push(p);
            self.sprites.push(Sprite2d {
                normal: Some(normal),
                ..Sprite2d::new(texture, p, Vec2::splat(0.22))
            });
        }
        for i in 0..self.options.lights {
            let hue = i as f32 / self.options.lights.max(1) as f32;
            self.lights.push(Light2d {
                color: [
                    0.6 + 0.4 * (hue * std::f32::consts::TAU).cos(),
                    0.6 + 0.4 * (hue * std::f32::consts::TAU + 2.1).cos(),
                    0.6 + 0.4 * (hue * std::f32::consts::TAU + 4.2).cos(),
                ],
                intensity: 1.5,
                height: 2.0,
                shadows: false,
                ..Light2d::point(Vec2::ZERO, half * 0.6)
            });
        }
        self.window = Some(window);
        self.renderer = Some((renderer, r2d));
        self.started = Instant::now();
        self.last = self.started;
        Ok(())
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f64();
        self.last = now;
        let t = (now - self.started).as_secs_f32();
        // Animation CPU de tous les sprites (comme un vrai jeu qui envoie ses positions).
        for (i, (s, base)) in self.sprites.iter_mut().zip(&self.base).enumerate() {
            let phase = i as f32 * 0.37;
            s.position = *base + Vec2::new((t * 1.3 + phase).sin(), (t * 1.1 + phase).cos()) * 0.05;
            s.rotation = t + phase;
        }
        let half = self.camera.view_height * 0.5;
        let n = self.lights.len().max(1) as f32;
        for (i, l) in self.lights.iter_mut().enumerate() {
            let a = t * 0.4 + i as f32 / n * std::f32::consts::TAU;
            l.position = Vec2::new(a.cos(), a.sin()) * half * (0.3 + 0.5 * ((i % 3) as f32 / 2.0));
        }
        let Some((renderer, r2d)) = self.renderer.as_mut() else {
            return Ok(());
        };
        let frame = Frame2d {
            lights: &self.lights,
            ambient: [0.15, 0.15, 0.2],
            lighting: self.options.lighting,
            shadows: false,
            ..Frame2d::unlit(&self.camera, &self.sprites)
        };
        renderer.render_custom(&mut |gpu, encoder, view, size| {
            r2d.draw(gpu, encoder, view, size, &frame)
        })?;
        let stats = r2d.stats();
        if (now - self.started).as_secs_f64() > 1.0 {
            self.frame_times.push(dt);
        }
        if now.duration_since(self.title_at) > Duration::from_millis(500) {
            self.title_at = now;
            let fps = 1.0 / dt.max(1e-6);
            if let Some(w) = &self.window {
                w.set_title(&format!(
                    "SimpleEngine — bench 2D | {} sprites | {} lumières | {fps:.0} FPS",
                    self.sprites.len(),
                    self.lights.len()
                ));
            }
        }
        if let Some(limit) = self.options.seconds
            && (now - self.started).as_secs_f64() >= limit
        {
            self.report(&stats);
            event_loop.exit();
        }
        Ok(())
    }

    fn report(&self, stats: &se_render2d::DrawStats) {
        let mut times = self.frame_times.clone();
        if times.is_empty() {
            println!("RÉSULTAT aucune image mesurée");
            return;
        }
        let total: f64 = times.iter().sum();
        times.sort_by(f64::total_cmp);
        let p95 = times[((times.len() as f64 * 0.95) as usize).min(times.len() - 1)];
        let adapter = self
            .renderer
            .as_ref()
            .map(|(r, _)| r.gpu().adapter_summary())
            .unwrap_or_default();
        println!(
            "RÉSULTAT sprites={} lumières={} éclairage={} appels_de_dessin={} images={} fps_moyen={:.1} image_ms_p95={:.2} gpu=« {adapter} »",
            stats.sprites,
            stats.lights,
            self.options.lighting,
            stats.draw_calls,
            times.len(),
            times.len() as f64 / total,
            p95 * 1000.0
        );
    }
}

impl ApplicationHandler for Bench {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        if let Err(e) = self.init(event_loop) {
            self.error = Some(e);
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                if let Some((_, r2d)) = &self.renderer {
                    self.report(&r2d.stats());
                }
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                if let Some((r, _)) = self.renderer.as_mut() {
                    r.resize(size.width, size.height);
                }
            }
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
    let options = Options::parse()?;
    let event_loop = EventLoop::new().context("création de la boucle d'événements impossible")?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let now = Instant::now();
    let mut bench = Bench {
        options,
        window: None,
        renderer: None,
        sprites: Vec::new(),
        base: Vec::new(),
        lights: Vec::new(),
        camera: Camera2d::default(),
        started: now,
        frame_times: Vec::new(),
        last: now,
        title_at: now,
        error: None,
    };
    event_loop.run_app(&mut bench)?;
    match bench.error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}
