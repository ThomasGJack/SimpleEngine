//! Démo / mesure phase 71 : Myriade, des milliers de lumières ombrées.
//!
//! Une ville de nuit (100 immeubles sur 160 × 160 m) éclairée par 1000 lumières : 440
//! réverbères chauds le long des rues et 560 enseignes et fenêtres colorées. Toutes
//! projettent des ombres (les 4 plus importantes par cubemap, les autres par lancer de rayons
//! dans le champ de Lueur). La caméra descend une avenue.
//!
//! `cargo run --release -p se_render --example myriade -- [options]`
//! - `--lights N` (défaut 1000) ;
//! - `--quality low|medium|high|ultra` (défaut `medium`) ;
//! - `--rays N` : rayons d'ombre par pixel (0 à 4, surcharge du préréglage) ;
//! - `--steps N` : pas par rayon (8 à 64, surcharge du préréglage) ;
//! - `--no-poles` : sans les poteaux des réverbères ;
//! - `--off` : Myriade coupé (8 lumières comme la phase 20, référence « avant ») ;
//! - `--seconds S` (défaut 10) : FPS moyen et pire image affichés à la fin (les 2 premières
//!   secondes ne comptent pas) ;
//! - `--no-vsync`, `--size LxH` (défaut 1920x1080), `--sky` (ciel de nuit de la phase 22) ;
//! - `--fsr S` : rendu à l'échelle S (ex. 0.67) puis FSR 1 (phase 24) ;
//! - `--still` (avec `--png`) : une image isolée, sans TAA (lumières visées = les plus fortes) ;
//! - `--png F` : une seule image hors écran écrite dans `F` (pas de fenêtre) ;
//! - `--frames N` (avec `--png`, défaut 24) : images calculées avant d'écrire la dernière ;
//!   La seconde moitié donne aussi les temps de la carte graphique, passe par passe ;
//! - `--moving` (avec `--png`) : la caméra avance pendant ces images, comme dans le jeu ;
//! - `--set chemin=valeur` (répétable) : surcharge d'un réglage du préréglage, chemin JSON de
//!   `PostSettings` (ex. `--set lueur.cascades=2 --set shadows.filter=\"pcf\"`), pour isoler
//!   ce qui coûte entre deux préréglages ;
//! - `--eye-height H` (défaut 6) : hauteur de la caméra, en mètres.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use glam::{Mat4, Quat, Vec3};
use se_render::{
    Camera3d, DirectionalLight, Frame3d, FrameStatus, ModelData, ModelId, ModelInstance,
    OffscreenRenderer, PointLight, PostSettings, Quality, Sky, Upscaling, WindowRenderer,
};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

struct Options {
    lights: usize,
    quality: Quality,
    rays: Option<u32>,
    steps: Option<u32>,
    off: bool,
    seconds: f32,
    vsync: bool,
    size: (u32, u32),
    sky: bool,
    png: Option<String>,
    fsr: Option<f32>,
    poles: bool,
    still: bool,
    frames: u32,
    moving: bool,
    overrides: Vec<(String, serde_json::Value)>,
    eye_height: f32,
    /// Réglages effectifs (préréglage + options), calculés une fois.
    settings: PostSettings,
}

fn options() -> Result<Options> {
    let mut o = Options {
        lights: 1000,
        quality: Quality::Medium,
        rays: None,
        steps: None,
        off: false,
        seconds: 10.0,
        vsync: true,
        size: (1920, 1080),
        sky: false,
        png: None,
        fsr: None,
        poles: true,
        still: false,
        frames: 24,
        moving: false,
        overrides: Vec::new(),
        eye_height: 6.0,
        settings: PostSettings::default(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--lights" => o.lights = args.next().context("--lights N")?.parse()?,
            "--quality" => {
                o.quality = match args.next().context("--quality NIVEAU")?.as_str() {
                    "low" => Quality::Low,
                    "medium" => Quality::Medium,
                    "high" => Quality::High,
                    "ultra" => Quality::Ultra,
                    other => bail!("--quality « {other} » : low, medium, high ou ultra"),
                }
            }
            "--rays" => o.rays = Some(args.next().context("--rays N")?.parse()?),
            "--steps" => o.steps = Some(args.next().context("--steps N")?.parse()?),
            "--off" => o.off = true,
            "--no-poles" => o.poles = false,
            "--still" => o.still = true,
            "--frames" => o.frames = args.next().context("--frames N")?.parse()?,
            "--moving" => o.moving = true,
            "--set" => {
                let text = args.next().context("--set chemin=valeur")?;
                let (path, value) = text
                    .split_once('=')
                    .with_context(|| format!("--set « {text} » : attendu chemin=valeur"))?;
                let value = serde_json::from_str(value)
                    .unwrap_or_else(|_| serde_json::Value::String(value.to_owned()));
                o.overrides.push((path.to_owned(), value));
            }
            "--eye-height" => o.eye_height = args.next().context("--eye-height H")?.parse()?,
            "--seconds" => o.seconds = args.next().context("--seconds S")?.parse()?,
            "--no-vsync" => o.vsync = false,
            "--sky" => o.sky = true,
            "--png" => o.png = Some(args.next().context("--png FICHIER")?),
            "--fsr" => o.fsr = Some(args.next().context("--fsr S")?.parse()?),
            "--size" => {
                let text = args.next().context("--size LxH")?;
                let (w, h) = text.split_once('x').context("--size LxH, ex. 1920x1080")?;
                o.size = (w.parse()?, h.parse()?);
            }
            other => bail!(
                "option inconnue « {other} » ; options : --lights N, --quality Q, --rays N, --steps N, \
                 --off, --no-poles, --still, --frames N, --moving, --seconds S, --no-vsync, --sky, --size LxH, --fsr S, --png F, \
                 --set chemin=valeur, --eye-height H"
            ),
        }
    }
    o.settings = settings(&o)?;
    Ok(o)
}

/// Petit générateur pseudo-aléatoire déterministe (même ville à chaque lancement).
fn hash(i: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFFFF) as f32 / 65535.0
}

/// Ville : sol, 10 × 10 immeubles, poteaux des réverbères.
fn city(cube: ModelId, poles: bool) -> Vec<ModelInstance> {
    let block = |center: Vec3, size: Vec3, tint: [f32; 4]| ModelInstance {
        tint,
        ..ModelInstance::new(
            cube,
            Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, center),
        )
    };
    let mut v = vec![block(
        Vec3::new(0.0, -0.1, 0.0),
        Vec3::new(200.0, 0.2, 200.0),
        [0.32, 0.32, 0.34, 1.0],
    )];
    for bx in 0..10 {
        for bz in 0..10 {
            let i = bx * 10 + bz;
            let h = 6.0 + hash(i) * 18.0;
            let c = 0.45 + hash(i + 500) * 0.35;
            v.push(block(
                Vec3::new(-72.0 + bx as f32 * 16.0, h * 0.5, -72.0 + bz as f32 * 16.0),
                Vec3::new(10.0, h, 10.0),
                [c, c * 0.95, c * 0.9, 1.0],
            ));
        }
    }
    for p in lamp_posts().into_iter().filter(|_| poles) {
        v.push(block(
            Vec3::new(p.x, 2.0, p.z),
            Vec3::new(0.15, 4.0, 0.15),
            [0.1, 0.1, 0.1, 1.0],
        ));
    }
    v
}

/// Réverbères : tous les 8 m le long des 22 rues (440).
fn lamp_posts() -> Vec<Vec3> {
    let mut v = Vec::new();
    for k in 0..11 {
        let line = -80.0 + k as f32 * 16.0 + 2.2;
        for j in 0..20 {
            let along = -76.0 + j as f32 * 8.0;
            v.push(Vec3::new(along, 0.0, line));
            v.push(Vec3::new(line, 0.0, along));
        }
    }
    v
}

/// `count` lumières : réverbères d'abord, puis enseignes et fenêtres sur les façades.
fn lights(count: usize) -> Vec<PointLight> {
    let mut v: Vec<PointLight> = lamp_posts()
        .into_iter()
        .map(|p| PointLight {
            // Au bout d'une crosse de 60 cm (pas juste au-dessus du poteau).
            position: Vec3::new(p.x + 0.6, 4.3, p.z),
            color: Vec3::new(1.0, 0.72, 0.4),
            intensity: 14.0,
            range: 9.0,
            shadows: true,
            ..PointLight::default()
        })
        .collect();
    let palette = [
        Vec3::new(1.0, 0.2, 0.3),
        Vec3::new(0.2, 0.6, 1.0),
        Vec3::new(0.3, 1.0, 0.4),
        Vec3::new(1.0, 0.85, 0.3),
        Vec3::new(0.8, 0.3, 1.0),
    ];
    let mut i = 0u32;
    while v.len() < count {
        let b = i % 100;
        let (bx, bz) = ((b / 10) as f32, (b % 10) as f32);
        let side = (hash(i * 7 + 1) * 4.0) as u32;
        let along = (hash(i * 7 + 2) - 0.5) * 8.0;
        let y = 1.5 + hash(i * 7 + 3) * 8.0;
        let (cx, cz) = (-72.0 + bx * 16.0, -72.0 + bz * 16.0);
        let position = match side {
            0 => Vec3::new(cx + 5.6, y, cz + along),
            1 => Vec3::new(cx - 5.6, y, cz + along),
            2 => Vec3::new(cx + along, y, cz + 5.6),
            _ => Vec3::new(cx + along, y, cz - 5.6),
        };
        v.push(PointLight {
            position,
            color: palette[(i % 5) as usize],
            intensity: 6.0,
            range: 6.0,
            shadows: true,
            ..PointLight::default()
        });
        i += 1;
    }
    v.truncate(count);
    v
}

/// Préréglage, options `--rays`, `--steps`, `--off`, puis surcharges `--set`.
fn settings(o: &Options) -> Result<PostSettings> {
    let mut s = PostSettings::preset(o.quality);
    s.myriade.enabled = !o.off;
    if let Some(r) = o.rays {
        s.myriade.shadow_rays = r;
    }
    if let Some(n) = o.steps {
        s.myriade.ray_steps = n;
    }
    if o.overrides.is_empty() {
        return Ok(s);
    }
    let mut json = serde_json::to_value(&s)?;
    for (path, value) in &o.overrides {
        let mut node = &mut json;
        for key in path.split('.') {
            let keys: Vec<String> = node
                .as_object()
                .map(|m| m.keys().cloned().collect())
                .unwrap_or_default();
            node = node.get_mut(key).with_context(|| {
                format!(
                    "--set {path} : « {key} » inconnu, champs : {}",
                    keys.join(", ")
                )
            })?;
        }
        *node = value.clone();
    }
    let s: PostSettings =
        serde_json::from_value(json).context("--set : valeur refusée par PostSettings")?;
    println!("Surcharges : {:?}", o.overrides);
    Ok(s)
}

fn post(o: &Options) -> PostSettings {
    o.settings.clone()
}

/// La caméra descend l'avenue centrale à `eye_height` m de haut (6 par défaut) (aller-retour de 40 s).
fn camera_at(t: f32, eye_height: f32) -> Camera3d {
    let z = 60.0 - ((t / 20.0) % 2.0 - 1.0).abs() * 120.0;
    let eye = Vec3::new(2.2, eye_height, z);
    Camera3d {
        fov_y: 65f32.to_radians(),
        far: 300.0,
        ..Camera3d::look_at(eye, Vec3::new(-6.0, 2.0, z - 30.0))
    }
}

fn frame<'a>(
    o: &Options,
    instances: &'a [ModelInstance],
    lights: &'a [PointLight],
    t: f32,
    continuous: bool,
) -> Frame3d<'a> {
    let sky = Sky {
        sun_direction: Vec3::new(0.3, 0.9, -0.2).normalize(),
        cloud_cover: 0.2,
        fog_density: 0.0,
        ..Sky::default()
    };
    let light = DirectionalLight {
        direction: Vec3::new(-0.3, -0.8, -0.4),
        color: Vec3::new(0.6, 0.7, 1.0),
        intensity: 0.04,
        ambient: Vec3::splat(0.01),
        shadows: true,
    };
    Frame3d {
        light,
        post: post(o),
        sky: o.sky.then_some(sky),
        clear_color: [0.01, 0.012, 0.03, 1.0],
        continuous,
        point_lights: lights,
        upscaling: o.fsr.map_or_else(Upscaling::default, Upscaling::fsr),
        ..Frame3d::new(camera_at(t, o.eye_height), instances)
    }
}

struct App {
    o: Options,
    window: Option<Arc<Window>>,
    renderer: Option<WindowRenderer>,
    instances: Vec<ModelInstance>,
    lights: Vec<PointLight>,
    start: Option<Instant>,
    frames: u32,
    worst: Duration,
    last: Option<Instant>,
    /// Somme et nombre des temps GPU mesurés (horodatages), après les 2 premières secondes.
    gpu_ms: (f64, u32),
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("SimpleEngine — Myriade")
            .with_inner_size(winit::dpi::PhysicalSize::new(self.o.size.0, self.o.size.1));
        let result = (|| -> Result<()> {
            let window = Arc::new(el.create_window(attrs)?);
            let mut renderer = WindowRenderer::new(window.clone())?;
            renderer.set_vsync(self.o.vsync);
            println!("GPU : {}", renderer.gpu().adapter_summary());
            let cube = renderer.load_model(&ModelData::cube(1.0, [1.0; 4]))?;
            self.instances = city(cube, self.o.poles);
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
                let mut f = frame(&self.o, &self.instances, &self.lights, t, true);
                f.dt = self
                    .last
                    .map_or(1.0 / 60.0, |l| (now - l).as_secs_f32().min(0.1));
                match r.render_3d(&f) {
                    Ok(FrameStatus::Presented) => {
                        if t > 2.0 {
                            self.frames += 1;
                            if let Some(ms) = r.gpu_frame_ms() {
                                self.gpu_ms.0 += ms;
                                self.gpu_ms.1 += 1;
                            }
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
                        w.set_title(&format!("SimpleEngine — Myriade — {fps:.0} FPS"));
                    }
                }
                if t >= self.o.seconds + 2.0 {
                    let fps = self.frames as f32 / (t - 2.0);
                    println!(
                        "Myriade {} ({} lumières, {}), {}x{}, FSR {:?} : {fps:.1} FPS en moyenne sur {:.0} s, pire image {:.1} ms",
                        if self.o.off { "coupé" } else { "actif" },
                        self.lights.len(),
                        self.o.quality.name(),
                        self.o.size.0,
                        self.o.size.1,
                        self.o.fsr,
                        t - 2.0,
                        self.worst.as_secs_f64() * 1000.0,
                    );
                    if self.gpu_ms.1 > 0 {
                        println!(
                            "GPU : {:.2} ms par image en moyenne",
                            self.gpu_ms.0 / f64::from(self.gpu_ms.1)
                        );
                    }
                    if let Ok(three) = r.renderer_3d() {
                        println!("{:?}", three.myriade_stats());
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
        let instances = city(cube, o.poles);
        let lights = lights(o.lights);
        // Images continues : le TAA et le lissage des rayons ont le temps de débruiter. La
        // dernière est toujours vue du même endroit, caméra en mouvement ou non.
        let count = if o.still { 1 } else { o.frames.max(1) };
        let mut image = None;
        let (mut gpu_ms, mut passes) = (0.0, Vec::<(String, f64)>::new());
        let timed = count / 2;
        for k in 1..=count {
            let t = if o.moving {
                10.0 - (count - k) as f32 / 60.0
            } else {
                0.0
            };
            image = Some(r.render_3d(&frame(&o, &instances, &lights, t, !o.still))?);
            if k <= count - timed {
                continue;
            }
            let profile = r.renderer_3d()?.profile();
            gpu_ms += f64::from(profile.gpu_ms);
            for pass in &profile.passes {
                match passes.iter_mut().find(|(n, _)| *n == pass.name) {
                    Some(known) => known.1 += f64::from(pass.ms),
                    None => passes.push((pass.name.clone(), f64::from(pass.ms))),
                }
            }
        }
        if timed > 0 {
            let n = f64::from(timed);
            println!("{} : GPU {:.3} ms", o.quality.name(), gpu_ms / n);
            passes.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (name, ms) in passes {
                println!("  {:7.3} ms  {name}", ms / n);
            }
        }
        let image = image.context("aucune image")?;
        std::fs::write(png, image.to_png()?)?;
        if let Ok(three) = r.renderer_3d() {
            println!("{:?}", three.myriade_stats());
        }
        println!("image écrite : {png}");
        return Ok(());
    }
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let lights = lights(o.lights);
    let mut app = App {
        o,
        window: None,
        renderer: None,
        instances: Vec::new(),
        lights,
        start: None,
        frames: 0,
        worst: Duration::ZERO,
        last: None,
        gpu_ms: (0.0, 0),
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}
