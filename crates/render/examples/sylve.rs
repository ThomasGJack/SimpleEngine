//! Démo / mesure phase 73 : Maille Sylve, forêt dense en vraie géométrie.
//!
//! Un million d'arbres feuillus (~23 000 triangles chacun : branches et feuilles) autour d'une
//! clairière, vent dans toute la forêt, ombres du soleil. Forêt hybride : vraie géométrie
//! (Maille) jusqu'à 60 m, imposteurs de la phase 21 au-delà.
//!
//! `cargo run --release -p se_render --example sylve -- [options]`
//! - `--trees N` (défaut 1000) : N × N arbres, un tous les 4 m ;
//! - `--fly` : survol au-dessus des cimes (sinon promenade dans la clairière) ;
//! - `--maille-distance M` (défaut 60) : vraie géométrie jusqu'à M mètres, imposteurs
//!   au-delà ; 0 = tout en Maille ;
//! - `--seconds S` (défaut 10) : FPS moyen et pire image affichés à la fin (les 2 premières
//!   secondes ne comptent pas) ;
//! - `--fsr ECHELLE` : rendu réduit puis agrandi par FSR 1 (ex. 0.67) ;
//! - `--threshold PX` (défaut 2) : erreur tolérée ; `--volume PX` (défaut 4) : rayon à l'écran
//!   sous lequel un arbre devient un volume ; `--no-occlusion` : arbres cachés dessinés ;
//! - `--no-sky`, `--no-shadows` : mesure du coût du ciel (et du vent) et des ombres ;
//! - `--lueur` : éclairage global Lueur (la forêt bloque et renvoie la lumière) ;
//!   `--quality bas|moyen|haut|ultra` (défaut bas) : préréglage complet, Lueur compris dès moyen ;
//! - `--no-vsync`, `--size LxH` (défaut 1920x1080) ;
//! - `--png F` : une seule image hors écran écrite dans `F` (pas de fenêtre).

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use glam::{Mat4, Vec2, Vec3};
use se_render::{
    Camera3d, FieldSettings, Frame3d, FrameStatus, GpuContext, LodMesh, MailleInstance, MailleMesh,
    MailleSettings, ModelData, ModelInstance, OffscreenRenderer, PostSettings, Quality, Renderer3d,
    ScatterInstance, Sky, Upscaling, WindowRenderer,
};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

struct Options {
    trees: u32,
    fly: bool,
    maille_distance: f32,
    seconds: f32,
    threshold: f32,
    volume: f32,
    occlusion: bool,
    sky: bool,
    shadows: bool,
    lueur: bool,
    quality: Quality,
    vsync: bool,
    size: (u32, u32),
    png: Option<String>,
    fsr: Option<f32>,
}

fn options() -> Result<Options> {
    let mut o = Options {
        trees: 1000,
        fly: false,
        maille_distance: 60.0,
        seconds: 10.0,
        threshold: 2.0,
        volume: 4.0,
        occlusion: true,
        sky: true,
        shadows: true,
        lueur: false,
        quality: Quality::Low,
        vsync: true,
        size: (1920, 1080),
        png: None,
        fsr: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--trees" => o.trees = args.next().context("--trees N")?.parse()?,
            "--fly" => o.fly = true,
            "--maille-distance" => {
                o.maille_distance = args.next().context("--maille-distance M")?.parse()?;
            }
            "--seconds" => o.seconds = args.next().context("--seconds S")?.parse()?,
            "--threshold" => o.threshold = args.next().context("--threshold PX")?.parse()?,
            "--volume" => o.volume = args.next().context("--volume PX")?.parse()?,
            "--no-occlusion" => o.occlusion = false,
            "--no-sky" => o.sky = false,
            "--no-shadows" => o.shadows = false,
            "--lueur" => o.lueur = true,
            "--quality" => {
                o.quality = match args.next().context("--quality NOM")?.as_str() {
                    "bas" => Quality::Low,
                    "moyen" => Quality::Medium,
                    "haut" => Quality::High,
                    "ultra" => Quality::Ultra,
                    other => anyhow::bail!(
                        "qualité inconnue « {other} » ; existantes : bas, moyen, haut, ultra"
                    ),
                };
            }
            "--no-vsync" => o.vsync = false,
            "--fsr" => o.fsr = Some(args.next().context("--fsr ECHELLE")?.parse()?),
            "--png" => o.png = Some(args.next().context("--png FICHIER")?),
            "--size" => {
                let text = args.next().context("--size LxH")?;
                let (w, h) = text.split_once('x').context("--size LxH, ex. 1920x1080")?;
                o.size = (w.parse()?, h.parse()?);
            }
            other => anyhow::bail!(
                "option inconnue « {other} » ; options : --trees N, --fly, --maille-distance M, --seconds S, \
                 --threshold PX, --volume PX, --no-occlusion, --no-sky, --no-shadows, --lueur, --quality NOM, --no-vsync, --size LxH, \
                 --png F, --fsr ECHELLE"
            ),
        }
    }
    Ok(o)
}

const SPACING: f32 = 4.0;
const CLEARING: f32 = 14.0;

/// Charge la forêt et renvoie le sol à dessiner.
fn setup(o: &Options, gpu: &GpuContext, r3: &mut Renderer3d) -> Result<Vec<ModelInstance>> {
    if !r3.maille().is_supported() {
        anyhow::bail!("Maille indisponible sur ce GPU (tampons de stockage insuffisants)");
    }
    let start = Instant::now();
    let model = ModelData::detailed_tree();
    let mesh = Arc::new(
        MailleMesh::from_lod_mesh_with_volume(&LodMesh::from_model(&model), "feuillu")
            .context("arbre vide")?,
    );
    println!(
        "arbre : {} triangles, {} niveaux, {} clusters, découpé en {:.1} s",
        mesh.triangle_count(),
        mesh.levels.len(),
        mesh.clusters.len(),
        start.elapsed().as_secs_f32()
    );
    let n = o.trees;
    let half = (n as f32 - 1.0) * SPACING * 0.5;
    let instances: Vec<MailleInstance> = (0..n * n)
        .filter_map(|i| {
            let h = i.wrapping_mul(2_654_435_761);
            let jx = (h & 0xff) as f32 / 255.0 - 0.5;
            let jz = ((h >> 8) & 0xff) as f32 / 255.0 - 0.5;
            let (x, z) = (
                (i % n) as f32 * SPACING - half + jx * SPACING * 0.6,
                (i / n) as f32 * SPACING - half + jz * SPACING * 0.6,
            );
            (Vec2::new(x, z).length() >= CLEARING).then(|| {
                MailleInstance::new(
                    Vec3::new(x, 0.0, z),
                    (h >> 16) as f32 * 0.001,
                    0.8 + ((h >> 24) & 0xff) as f32 / 255.0 * 0.5,
                )
            })
        })
        .collect();
    let count = instances.len() as u64;
    let total = mesh.triangle_count() as u64 * count;
    let settings = MailleSettings {
        threshold: o.threshold,
        visible_capacity: 1 << 21,
        wind: 0.04,
        wind_height: (mesh.bounds.0.y + mesh.bounds.1).max(0.5),
        volume_radius: o.volume,
        double_sided: true,
        occlusion: o.occlusion,
        max_distance: o.maille_distance,
        ..MailleSettings::default()
    };
    if o.maille_distance > 0.0 {
        let far: Vec<ScatterInstance> = instances
            .iter()
            .map(|i| {
                let (scale, rotation, position) = i.transform.to_scale_rotation_translation();
                ScatterInstance {
                    position,
                    yaw: rotation.to_euler(glam::EulerRot::YXZ).0,
                    scale: scale.x,
                    ..Default::default()
                }
            })
            .collect();
        let field = FieldSettings {
            draw_distance: 3000.0,
            impostor_distance: Some(o.maille_distance),
            near_cutoff: o.maille_distance,
            ..FieldSettings::default()
        };
        r3.add_field(gpu, &model, far, field)?;
    }
    r3.maille_mut().add_model(gpu, mesh, instances, settings)?;
    println!(
        "forêt : {count} arbres, {:.1} milliards de triangles",
        total as f64 / 1e9
    );
    // Dalle fine : le champ de distance de Lueur garde un sol mince (un plan de 20 km d'un
    // seul tenant aurait des voxels de 600 m).
    let ground = r3.load_model(gpu, &ModelData::cube(1.0, [0.3, 0.35, 0.2, 1.0]))?;
    let slab = Mat4::from_translation(Vec3::new(0.0, -0.1, 0.0))
        * Mat4::from_scale(Vec3::new(20_000.0, 0.2, 20_000.0));
    Ok(vec![ModelInstance::new(ground, slab)])
}

fn frame<'a>(o: &Options, t: f32, ground: &'a [ModelInstance]) -> Frame3d<'a> {
    let a = t * 0.1;
    let (eye, target) = if o.fly {
        let eye = Vec3::new(a.cos() * 60.0, 28.0, a.sin() * 60.0);
        (eye, eye + Vec3::new(-a.sin(), -0.35, a.cos()) * 10.0)
    } else {
        let eye = Vec3::new(a.cos() * 5.0, 1.7, a.sin() * 5.0);
        (
            eye,
            Vec3::new((a + 0.8).cos() * 30.0, 4.0, (a + 0.8).sin() * 30.0),
        )
    };
    let mut f = Frame3d::new(
        Camera3d {
            far: 6000.0,
            fov_y: 65f32.to_radians(),
            ..Camera3d::look_at(eye, target)
        },
        ground,
    );
    let sky = Sky {
        sun_direction: Vec3::new(-0.5, -0.6, -0.3).normalize(),
        wind: Vec2::new(6.0, 2.0),
        time: t,
        ..Sky::default()
    };
    f.light = sky.light();
    f.light.shadows = o.shadows;
    // Mesure : sans ciel, plus de vent non plus (il vient du ciel).
    f.sky = o.sky.then_some(sky);
    f.post = PostSettings::preset(o.quality);
    if o.lueur {
        f.post.lueur = PostSettings::preset(Quality::Medium).lueur;
    }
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
    ground: Vec<ModelInstance>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("SimpleEngine — Maille Sylve")
            .with_inner_size(winit::dpi::PhysicalSize::new(self.o.size.0, self.o.size.1));
        let result = (|| -> Result<()> {
            let window = Arc::new(el.create_window(attrs)?);
            let mut renderer = WindowRenderer::new(window.clone())?;
            renderer.set_vsync(self.o.vsync);
            println!("GPU : {}", renderer.gpu().adapter_summary());
            let (gpu, r3) = renderer.gpu_and_renderer_3d()?;
            self.ground = setup(&self.o, gpu, r3)?;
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
                let mut f = frame(&self.o, t, &self.ground);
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
                        w.set_title(&format!("SimpleEngine — Maille Sylve — {fps:.0} FPS"));
                    }
                }
                if t >= self.o.seconds + 2.0 {
                    let fps = self.frames as f32 / (t - 2.0);
                    println!(
                        "Maille Sylve {}x{} : {fps:.1} FPS en moyenne sur {:.0} s, pire image {:.1} ms",
                        self.o.size.0,
                        self.o.size.1,
                        t - 2.0,
                        self.worst.as_secs_f64() * 1000.0,
                    );
                    if let Ok((gpu, r3)) = r.gpu_and_renderer_3d() {
                        println!("{}", r3.profile().summary());
                        println!("{:?}", r3.lueur_stats());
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
        let ground = setup(&o, gpu, r3)?;
        let f = frame(&o, 3.0, &ground);
        for _ in 0..12 {
            r.render_3d(&f)?;
        }
        let image = r.render_3d(&f)?;
        std::fs::write(png, image.to_png()?)?;
        let (gpu, r3) = r.gpu_and_renderer_3d()?;
        println!("{:?}", r3.lueur_stats());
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
        ground: Vec::new(),
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}
