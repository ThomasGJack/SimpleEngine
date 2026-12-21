//! Démo / mesure phase 70 : Lueur, éclairage global dynamique.
//!
//! Une pièce de 6 × 3 × 6 m éclairée seulement par une fenêtre (mur rouge à l'ouest, sol
//! extérieur), la caméra tourne lentement et le volet s'ouvre et se ferme toutes les
//! 2 secondes (le champ de la scène est refait à chaque fois).
//!
//! `cargo run --release -p se_render --example lueur -- [options]`
//! - `--lueur off|auto|software|hardware` (défaut `auto`) : `off` = rendu sans Lueur ni
//!   sondes (référence « avant ») ;
//! - `--quality low|medium|high|ultra` (défaut `medium`) ;
//! - `--seconds S` (défaut 10) : FPS moyen et pire image affichés à la fin (les 2 premières
//!   secondes ne comptent pas) ;
//! - `--hour H` (défaut 9) : heure du soleil ; `--day` : le soleil fait un tour en 20 s ;
//! - `--no-vsync`, `--size LxH` (défaut 1920x1080), `--no-sky` ;
//! - `--rays N`, `--cascades N` : surcharges des réglages de Lueur (mesures) ;
//! - `--fsr S` : rendu à l'échelle S (ex. 0.67) puis FSR 1 (phase 24) ;
//! - `--png F` : une seule image hors écran écrite dans `F` (pas de fenêtre).

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use glam::{Mat4, Quat, Vec3};
use se_render::{
    Camera3d, DirectionalLight, Frame3d, FrameStatus, LueurMode, ModelData, ModelId, ModelInstance,
    OffscreenRenderer, PostSettings, Quality, Sky, Upscaling, WindowRenderer,
};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

struct Options {
    lueur: Option<LueurMode>,
    quality: Quality,
    seconds: f32,
    hour: f32,
    day: bool,
    vsync: bool,
    size: (u32, u32),
    sky: bool,
    png: Option<String>,
    fsr: Option<f32>,
    rays: Option<u32>,
    cascades: Option<u32>,
}

fn options() -> Result<Options> {
    let mut o = Options {
        lueur: Some(LueurMode::Auto),
        quality: Quality::Medium,
        seconds: 10.0,
        hour: 9.0,
        day: false,
        vsync: true,
        size: (1920, 1080),
        sky: true,
        png: None,
        fsr: None,
        rays: None,
        cascades: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--lueur" => {
                o.lueur = match args
                    .next()
                    .context("--lueur off|auto|software|hardware")?
                    .as_str()
                {
                    "off" => None,
                    "auto" => Some(LueurMode::Auto),
                    "software" => Some(LueurMode::Software),
                    "hardware" => Some(LueurMode::Hardware),
                    other => bail!("--lueur « {other} » : off, auto, software ou hardware"),
                }
            }
            "--quality" => {
                o.quality = match args.next().context("--quality NIVEAU")?.as_str() {
                    "low" => Quality::Low,
                    "medium" => Quality::Medium,
                    "high" => Quality::High,
                    "ultra" => Quality::Ultra,
                    other => bail!("--quality « {other} » : low, medium, high ou ultra"),
                }
            }
            "--seconds" => o.seconds = args.next().context("--seconds S")?.parse()?,
            "--hour" => o.hour = args.next().context("--hour H")?.parse()?,
            "--day" => o.day = true,
            "--no-vsync" => o.vsync = false,
            "--no-sky" => o.sky = false,
            "--png" => o.png = Some(args.next().context("--png FICHIER")?),
            "--fsr" => o.fsr = Some(args.next().context("--fsr S")?.parse()?),
            "--rays" => o.rays = Some(args.next().context("--rays N")?.parse()?),
            "--cascades" => o.cascades = Some(args.next().context("--cascades N")?.parse()?),
            "--size" => {
                let text = args.next().context("--size LxH")?;
                let (w, h) = text.split_once('x').context("--size LxH, ex. 1920x1080")?;
                o.size = (w.parse()?, h.parse()?);
            }
            other => bail!(
                "option inconnue « {other} » ; options : --lueur off|auto|software|hardware, \
                 --quality Q, --seconds S, --hour H, --day, --no-vsync, --no-sky, --size LxH, --fsr S, --rays N, --cascades N, --png F"
            ),
        }
    }
    Ok(o)
}

/// Pièce (murs de 20 cm), fenêtre dans le mur est ; `shutter` : volet fermé.
fn room(cube: ModelId, shutter: bool) -> Vec<ModelInstance> {
    let block = |center: Vec3, size: Vec3, tint: [f32; 4]| ModelInstance {
        tint,
        ..ModelInstance::new(
            cube,
            Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, center),
        )
    };
    let wall = [0.85, 0.82, 0.78, 1.0];
    let red = [0.85, 0.2, 0.15, 1.0];
    let mut v = vec![
        block(
            Vec3::new(0.0, -0.1, 0.0),
            Vec3::new(6.4, 0.2, 6.4),
            [0.75, 0.55, 0.35, 1.0],
        ),
        block(Vec3::new(0.0, 3.1, 0.0), Vec3::new(6.4, 0.2, 6.4), wall),
        block(Vec3::new(-3.1, 1.5, 0.0), Vec3::new(0.2, 3.0, 6.4), red),
        block(Vec3::new(0.0, 1.5, -3.1), Vec3::new(6.4, 3.0, 0.2), wall),
        block(Vec3::new(0.0, 1.5, 3.1), Vec3::new(6.4, 3.0, 0.2), wall),
        block(Vec3::new(3.1, 0.5, 0.0), Vec3::new(0.2, 1.0, 6.4), wall),
        block(Vec3::new(3.1, 2.6, 0.0), Vec3::new(0.2, 0.8, 6.4), wall),
        block(Vec3::new(3.1, 1.6, -2.1), Vec3::new(0.2, 1.2, 2.2), wall),
        block(Vec3::new(3.1, 1.6, 2.1), Vec3::new(0.2, 1.2, 2.2), wall),
        block(
            Vec3::new(10.0, -0.15, 0.0),
            Vec3::new(13.0, 0.1, 20.0),
            [0.3, 0.45, 0.2, 1.0],
        ),
        // Quelques meubles (cubes) pour les ombres et les rebonds colorés.
        block(
            Vec3::new(-1.5, 0.4, -1.8),
            Vec3::new(1.6, 0.8, 0.9),
            [0.2, 0.35, 0.7, 1.0],
        ),
        block(
            Vec3::new(1.2, 0.5, -2.4),
            Vec3::new(0.6, 1.0, 0.6),
            [0.9, 0.8, 0.3, 1.0],
        ),
    ];
    if shutter {
        v.push(block(
            Vec3::new(3.1, 1.6, 0.0),
            Vec3::new(0.12, 1.2, 2.0),
            [0.4, 0.3, 0.2, 1.0],
        ));
    }
    v
}

fn sun_direction(hour: f32) -> Vec3 {
    let angle = (hour - 6.0) / 12.0 * std::f32::consts::PI;
    let elevation = angle.sin() * 65f32.to_radians();
    let to_sun = Vec3::new(angle.cos(), elevation.sin().max(-0.4), -0.35);
    -to_sun.normalize()
}

fn post(o: &Options) -> PostSettings {
    let mut s = PostSettings::preset(o.quality);
    match o.lueur {
        Some(mode) => {
            s.lueur.enabled = true;
            s.lueur.mode = mode;
            if let Some(r) = o.rays {
                s.lueur.rays_per_probe = r;
            }
            if let Some(c) = o.cascades {
                s.lueur.cascades = c;
            }
        }
        None => {
            s.lueur.enabled = false;
            s.gi.enabled = false;
        }
    }
    s
}

fn camera_at(t: f32) -> Camera3d {
    let a = 0.785 + (t * 0.15).sin() * 0.5;
    let eye = Vec3::new(2.4 * a.cos() * 1.41, 1.7, 2.4 * a.sin() * 1.41);
    Camera3d {
        fov_y: 70f32.to_radians(),
        ..Camera3d::look_at(eye, Vec3::new(-2.0, 1.0, -2.0))
    }
}

fn frame<'a>(o: &Options, instances: &'a [ModelInstance], t: f32, continuous: bool) -> Frame3d<'a> {
    let hour = if o.day {
        (o.hour + t * 1.2) % 24.0
    } else {
        o.hour
    };
    let sky = Sky {
        sun_direction: sun_direction(hour),
        cloud_cover: 0.0,
        fog_density: 0.0,
        ..Sky::default()
    };
    let light = DirectionalLight {
        ambient: Vec3::ZERO,
        ..sky.light()
    };
    Frame3d {
        light,
        post: post(o),
        sky: o.sky.then_some(sky),
        continuous,
        upscaling: o.fsr.map_or_else(Upscaling::default, Upscaling::fsr),
        ..Frame3d::new(camera_at(t), instances)
    }
}

struct App {
    o: Options,
    window: Option<Arc<Window>>,
    renderer: Option<WindowRenderer>,
    cube: Option<ModelId>,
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
            .with_title("SimpleEngine — Lueur")
            .with_inner_size(winit::dpi::PhysicalSize::new(self.o.size.0, self.o.size.1));
        let result = (|| -> Result<()> {
            let window = Arc::new(el.create_window(attrs)?);
            let mut renderer = WindowRenderer::new(window.clone())?;
            renderer.set_vsync(self.o.vsync);
            println!("GPU : {}", renderer.gpu().adapter_summary());
            self.cube = Some(renderer.load_model(&ModelData::cube(1.0, [1.0; 4]))?);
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
                let (Some(r), Some(cube)) = (&mut self.renderer, self.cube) else {
                    return;
                };
                let now = Instant::now();
                let start = *self.start.get_or_insert(now);
                let t = now.duration_since(start).as_secs_f32();
                let shutter = (t / 2.0) as u32 % 2 == 1;
                let instances = room(cube, shutter);
                let mut f = frame(&self.o, &instances, t, true);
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
                        w.set_title(&format!("SimpleEngine — Lueur — {fps:.0} FPS"));
                    }
                }
                if t >= self.o.seconds + 2.0 {
                    let fps = self.frames as f32 / (t - 2.0);
                    println!(
                        "Lueur {} ({}), {}x{}, FSR {:?} : {fps:.1} FPS en moyenne sur {:.0} s, pire image {:.1} ms",
                        self.o.lueur.map_or("coupée", LueurMode::name),
                        self.o.quality.name(),
                        self.o.size.0,
                        self.o.size.1,
                        self.o.fsr,
                        t - 2.0,
                        self.worst.as_secs_f64() * 1000.0,
                    );
                    if let Ok(three) = r.renderer_3d() {
                        println!("{:?}", three.lueur_stats());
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
        let cube = r.load_model(&ModelData::cube(1.0, [1.0; 4]))?;
        let instances = room(cube, false);
        let image = r.render_3d(&frame(&o, &instances, 0.0, false))?;
        std::fs::write(png, image.to_png()?)?;
        if let Ok(three) = r.renderer_3d() {
            println!("{:?}", three.lueur_stats());
        }
        println!("image écrite : {png}");
        return Ok(());
    }
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App {
        o,
        window: None,
        renderer: None,
        cube: None,
        start: None,
        frames: 0,
        worst: Duration::ZERO,
        last: None,
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}
