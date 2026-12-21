//! Démo / mesure phase 72 : Maille, géométrie virtualisée.
//!
//! Un champ de rochers très détaillés (sphères bosselées) survolé par la caméra. Par défaut :
//! 1600 rochers × 327 680 triangles = 524 millions de triangles.
//!
//! `cargo run --release -p se_render --example maille -- [options]`
//! - `--grid N` (défaut 40) : N × N rochers ; `--detail D` (défaut 7) : 20 × 4^D triangles
//!   par rocher ;
//! - `--seconds S` (défaut 10) : FPS moyen et pire image affichés à la fin (les 2 premières
//!   secondes ne comptent pas) ;
//! - `--fsr ECHELLE` : rendu réduit puis agrandi par FSR 1 (ex. 0.67) ;
//! - `--threshold PX` (défaut 1) : erreur tolérée ; `--no-software` : tout en matériel ;
//! - `--no-vsync`, `--size LxH` (défaut 1920x1080) ;
//! - `--png F` : une seule image hors écran écrite dans `F` (pas de fenêtre).

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use glam::Vec3;
use se_render::{
    Camera3d, DirectionalLight, Frame3d, FrameStatus, GpuContext, MailleInstance, MailleMesh,
    MailleSettings, OffscreenRenderer, PostSettings, Quality, Renderer3d, Upscaling,
    WindowRenderer, rock_mesh,
};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

struct Options {
    grid: u32,
    detail: u32,
    seconds: f32,
    threshold: f32,
    software: bool,
    vsync: bool,
    size: (u32, u32),
    png: Option<String>,
    fsr: Option<f32>,
}

fn options() -> Result<Options> {
    let mut o = Options {
        grid: 40,
        detail: 7,
        seconds: 10.0,
        threshold: 1.0,
        software: true,
        vsync: true,
        size: (1920, 1080),
        png: None,
        fsr: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--grid" => o.grid = args.next().context("--grid N")?.parse()?,
            "--detail" => o.detail = args.next().context("--detail D")?.parse()?,
            "--seconds" => o.seconds = args.next().context("--seconds S")?.parse()?,
            "--threshold" => o.threshold = args.next().context("--threshold PX")?.parse()?,
            "--no-software" => o.software = false,
            "--no-vsync" => o.vsync = false,
            "--fsr" => o.fsr = Some(args.next().context("--fsr ECHELLE")?.parse()?),
            "--png" => o.png = Some(args.next().context("--png FICHIER")?),
            "--size" => {
                let text = args.next().context("--size LxH")?;
                let (w, h) = text.split_once('x').context("--size LxH, ex. 1920x1080")?;
                o.size = (w.parse()?, h.parse()?);
            }
            other => bail!(
                "option inconnue « {other} » ; options : --grid N, --detail D, --seconds S, \
                 --threshold PX, --no-software, --no-vsync, --size LxH, --png F, --fsr ECHELLE"
            ),
        }
    }
    if o.detail > 8 {
        bail!(
            "--detail {} : 8 au plus (1,3 million de triangles par rocher)",
            o.detail
        );
    }
    Ok(o)
}

const SPACING: f32 = 6.0;

fn setup(o: &Options, gpu: &GpuContext, r3: &mut Renderer3d) -> Result<u64> {
    if !r3.maille().is_supported() {
        bail!("Maille indisponible sur ce GPU (tampons de stockage insuffisants)");
    }
    let start = Instant::now();
    let mesh = Arc::new(
        MailleMesh::from_lod_mesh(&rock_mesh(o.detail, 3), "rocher").context("rocher vide")?,
    );
    println!(
        "rocher : {} triangles, {} niveaux, {} clusters, découpé en {:.1} s",
        mesh.triangle_count(),
        mesh.levels.len(),
        mesh.clusters.len(),
        start.elapsed().as_secs_f32()
    );
    let n = o.grid;
    let half = (n as f32 - 1.0) * SPACING * 0.5;
    let instances: Vec<MailleInstance> = (0..n * n)
        .map(|i| {
            let (x, z) = (
                (i % n) as f32 * SPACING - half,
                (i / n) as f32 * SPACING - half,
            );
            MailleInstance::new(
                Vec3::new(x, 1.0, z),
                i as f32 * 0.7,
                1.0 + (i % 7) as f32 * 0.15,
            )
        })
        .collect();
    let total = mesh.triangle_count() as u64 * u64::from(n * n);
    let settings = MailleSettings {
        threshold: o.threshold,
        software_radius: if o.software { 10.0 } else { 0.0 },
        ..MailleSettings::default()
    };
    r3.maille_mut().add_model(gpu, mesh, instances, settings)?;
    println!(
        "scène : {} rochers, {:.0} millions de triangles",
        n * n,
        total as f64 / 1e6
    );
    Ok(total)
}

fn frame(o: &Options, t: f32) -> Frame3d<'static> {
    let half = (o.grid as f32 - 1.0) * SPACING * 0.5;
    let a = t * 0.12;
    let eye = Vec3::new(
        a.cos() * half * 0.7,
        4.0 + (t * 0.3).sin() * 2.5,
        a.sin() * half * 0.7,
    );
    let target = Vec3::new(
        (a + 0.6).cos() * half * 0.5,
        0.5,
        (a + 0.6).sin() * half * 0.5,
    );
    let mut f = Frame3d::new(
        Camera3d {
            far: 4000.0,
            fov_y: 65f32.to_radians(),
            ..Camera3d::look_at(eye, target)
        },
        &[],
    );
    f.light = DirectionalLight {
        direction: Vec3::new(-0.4, -0.8, -0.3),
        ..DirectionalLight::default()
    };
    f.post = PostSettings::preset(Quality::Low);
    if let Some(scale) = o.fsr {
        f.upscaling = Upscaling::fsr(scale);
    }
    f.continuous = true;
    f
}

struct App {
    o: Options,
    window: Option<Arc<Window>>,
    renderer: Option<WindowRenderer>,
    start: Option<Instant>,
    frames: u32,
    worst: Duration,
    last: Option<Instant>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("SimpleEngine — Maille")
            .with_inner_size(winit::dpi::PhysicalSize::new(self.o.size.0, self.o.size.1));
        let result = (|| -> Result<()> {
            let window = Arc::new(el.create_window(attrs)?);
            let mut renderer = WindowRenderer::new(window.clone())?;
            renderer.set_vsync(self.o.vsync);
            println!("GPU : {}", renderer.gpu().adapter_summary());
            let (gpu, r3) = renderer.gpu_and_renderer_3d()?;
            setup(&self.o, gpu, r3)?;
            self.window = Some(window);
            self.renderer = Some(renderer);
            Ok(())
        })();
        if let Err(e) = result {
            eprintln!("{e:#}");
            el.exit();
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(size) => {
                if let Some(r) = &mut self.renderer {
                    r.resize(size.width, size.height);
                }
            }
            WindowEvent::RedrawRequested => {
                let Some(r) = &mut self.renderer else {
                    return;
                };
                let now = Instant::now();
                let start = *self.start.get_or_insert(now);
                let t = now.duration_since(start).as_secs_f32();
                let mut f = frame(&self.o, t);
                f.dt = self
                    .last
                    .map_or(1.0 / 60.0, |l| (now - l).as_secs_f32().min(0.1));
                match r.render_3d(&f) {
                    Ok(FrameStatus::Presented) => {
                        if t > 2.0 {
                            self.frames += 1;
                            if let Some(last) = self.last {
                                self.worst = self.worst.max(now - last);
                            }
                        }
                        self.last = Some(now);
                    }
                    Ok(_) => {}
                    Err(e) => {
                        eprintln!("{e}");
                        el.exit();
                    }
                }
                if t > 2.0 && self.frames.is_multiple_of(60) {
                    let fps = self.frames as f32 / (t - 2.0);
                    if let Some(w) = &self.window {
                        w.set_title(&format!("SimpleEngine — Maille — {fps:.0} FPS"));
                    }
                }
                if t >= self.o.seconds + 2.0 {
                    let fps = self.frames as f32 / (t - 2.0);
                    println!(
                        "Maille {}x{} : {fps:.1} FPS en moyenne sur {:.0} s, pire image {:.1} ms",
                        self.o.size.0,
                        self.o.size.1,
                        t - 2.0,
                        self.worst.as_secs_f64() * 1000.0,
                    );
                    if let Ok((gpu, r3)) = r.gpu_and_renderer_3d() {
                        match r3.maille().read_frame_stats(gpu) {
                            Ok(s) => println!("{s:?}"),
                            Err(e) => eprintln!("{e}"),
                        }
                    }
                    el.exit();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _: &ActiveEventLoop) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }
}

fn main() -> Result<()> {
    let o = options()?;
    if let Some(png) = &o.png {
        let mut r = OffscreenRenderer::new(o.size.0, o.size.1)?;
        println!("GPU : {}", r.gpu().adapter_summary());
        let (gpu, r3) = r.gpu_and_renderer_3d()?;
        setup(&o, gpu, r3)?;
        let f = frame(&o, 3.0);
        for _ in 0..12 {
            r.render_3d(&f)?;
        }
        let image = r.render_3d(&f)?;
        std::fs::write(png, image.to_png()?)?;
        let (gpu, r3) = r.gpu_and_renderer_3d()?;
        println!("{:?}", r3.maille().read_frame_stats(gpu)?);
        println!("image écrite : {png}");
        return Ok(());
    }
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App {
        o,
        window: None,
        renderer: None,
        start: None,
        frames: 0,
        worst: Duration::ZERO,
        last: None,
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}
