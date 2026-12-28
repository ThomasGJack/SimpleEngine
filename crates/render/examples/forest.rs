//! Démo / mesure phase 21 : forêt d'un million d'arbres (culling GPU, LOD, imposteurs).
//!
//! `cargo run --release -p se_render --example forest -- [options]`
//! - `--count N` (défaut 1 000 000), `--seconds S` (défaut 10) : vol automatique au-dessus de
//!   la forêt, FPS moyen et pire image affichés à la fin ;
//! - `--png F` : une seule image hors écran écrite dans `F` (pas de fenêtre) ;
//! - `--no-impostors` : imposteurs désactivés (comparaison) ;
//! - `--no-thinning` : pas d'éclaircissement des imposteurs lointains (comparaison) ;
//! - `--no-vsync` ;
//! - `--arbres N` : quatre espèces qui ont poussé (phase 178), en N arbres différents chacune ;
//! - `--fsr S` : rendu à l'échelle S (ex. 0.67) puis FSR 1 ; `--bilinear S` : agrandissement
//!   bilinéaire (comparaison) ; `--dynamic FPS` : résolution dynamique (FSR 1) visant FPS ;
//! - `--nature` : ciel physique, nuages volumétriques, brouillard et herbe dense (scène
//!   limitée par les pixels, mesure de l'upscaling) ; `--size LxH` : taille de la fenêtre.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use glam::{Mat4, Vec2, Vec3};
use se_render::{
    Camera3d, DirectionalLight, DynamicResolution, FieldSettings, Frame3d, FrameStatus, GrassPatch,
    ModelData, ModelInstance, OffscreenRenderer, ScatterSettings, Sky, UpscaleMode, Upscaling,
    WindowRenderer,
};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

struct Options {
    count: usize,
    seconds: f32,
    png: Option<String>,
    impostors: bool,
    thinning: bool,
    vsync: bool,
    upscaling: Upscaling,
    dynamic: Option<f32>,
    nature: bool,
    trees: u32,
    size: (u32, u32),
}

fn options() -> Result<Options> {
    let mut o = Options {
        count: 1_000_000,
        seconds: 10.0,
        png: None,
        impostors: true,
        thinning: true,
        vsync: true,
        upscaling: Upscaling::default(),
        dynamic: None,
        nature: false,
        trees: 0,
        size: (1280, 720),
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--count" => o.count = args.next().context("--count N")?.parse()?,
            "--seconds" => o.seconds = args.next().context("--seconds S")?.parse()?,
            "--png" => o.png = Some(args.next().context("--png F")?),
            "--no-impostors" => o.impostors = false,
            "--no-thinning" => o.thinning = false,
            "--no-vsync" => o.vsync = false,
            "--fsr" => o.upscaling = Upscaling::fsr(args.next().context("--fsr S")?.parse()?),
            "--bilinear" => {
                o.upscaling = Upscaling {
                    mode: UpscaleMode::Bilinear,
                    scale: args.next().context("--bilinear S")?.parse()?,
                    sharpness: 0.0,
                }
            }
            "--nature" => o.nature = true,
            "--arbres" => o.trees = args.next().context("--arbres N")?.parse()?,
            "--size" => {
                let v = args.next().context("--size LxH")?;
                let (w, h) = v.split_once('x').context("--size LxH, ex. 1920x1080")?;
                o.size = (w.parse()?, h.parse()?);
            }
            "--dynamic" => o.dynamic = Some(args.next().context("--dynamic FPS")?.parse()?),
            other => anyhow::bail!(
                "option inconnue « {other} » ; options : --count N, --seconds S, --png F, \
                 --no-impostors, --no-thinning, --no-vsync, --fsr S, --bilinear S, --dynamic FPS, --nature, --arbres N, --size LxH"
            ),
        }
    }
    Ok(o)
}

type Field = (ModelData, Vec<se_render::ScatterInstance>, FieldSettings);

/// Quatre espèces, en `trees` arbres différents chacune, à la hauteur des arbres simples : autant
/// de feuillage à l'écran que dans la forêt habituelle.
fn grown(o: &Options, settings: FieldSettings) -> Result<Vec<Field>> {
    let kinds = [
        ("spruce", 0.4),
        ("pine", 0.3),
        ("oak", 0.15),
        ("birch", 0.15),
    ];
    let mut out = Vec::new();
    for (rank, (name, share)) in kinds.into_iter().enumerate() {
        let recipe = se_tree::Recipe {
            height: Some(7.5),
            ..se_tree::Recipe::new(name, 1)?
        };
        let family = se_look::tree_family(&recipe.into(), o.trees, false)?;
        let all = ScatterSettings {
            count: (o.count as f32 * share) as usize,
            center: Vec3::ZERO,
            area: Vec2::splat(2000.0),
            seed: rank as u64 + 1,
            scale: (0.7, 1.4),
        }
        .generate();
        let mut shares = vec![Vec::new(); family.len()];
        for (i, tree) in all.into_iter().enumerate() {
            shares[se_tree::pick(i as u64, family.len())].push(tree);
        }
        // Comme dans un jeu (`se_look::tree_distances`), pour les plus grands du champ.
        let (simple, picture, thinner) = se_look::tree_distances(7.5 * 1.4);
        let settings = FieldSettings {
            lod1_distance: Some(simple),
            impostor_distance: settings.impostor_distance.or(Some(picture)),
            thin_distance: settings.thin_distance.or(Some(thinner)),
            cell_size: settings.cell_size * (family.len() as f32).sqrt(),
            ..settings
        };
        out.extend(
            family
                .into_iter()
                .zip(shares)
                .map(|(m, s)| (m, s, settings)),
        );
    }
    Ok(out)
}

/// Les deux espèces : 70 % de sapins, 30 % de feuillus, sur 2 km × 2 km.
fn fields(o: &Options) -> Result<Vec<Field>> {
    let settings = FieldSettings {
        draw_distance: 2500.0,
        impostor_distance: if o.impostors { None } else { Some(1e9) },
        thin_distance: if o.thinning { None } else { Some(0.0) },
        ..FieldSettings::default()
    };
    if o.trees > 0 {
        return grown(o, settings);
    }
    let pines = o.count * 7 / 10;
    [
        (ModelData::pine_tree(), pines, 1, (0.7, 1.4)),
        (ModelData::broadleaf_tree(), o.count - pines, 2, (0.8, 1.3)),
    ]
    .into_iter()
    .map(|(model, count, seed, scale)| {
        let instances = ScatterSettings {
            count,
            center: Vec3::ZERO,
            area: Vec2::splat(2000.0),
            seed,
            scale,
        }
        .generate();
        Ok((model, instances, settings))
    })
    .collect()
}

/// Vol circulaire au-dessus de la forêt.
/// Ciel nuageux et brumeux de `--nature`.
fn nature_sky(t: f32) -> Sky {
    Sky {
        sun_direction: Vec3::new(-0.4, -0.6, -0.3).normalize(),
        cloud_cover: 0.7,
        fog_density: 0.4,
        time: t,
        ..Sky::default()
    }
}

/// Herbe dense autour de la caméra de `--nature`.
fn nature_grass(camera: &Camera3d) -> GrassPatch {
    GrassPatch {
        center: Vec3::new(camera.position.x, 0.0, camera.position.z),
        area: Vec2::splat(400.0),
        density: 60.0,
        height: 0.5,
        radius: 60.0,
        color: Vec3::new(0.3, 0.5, 0.15),
        ground: None,
    }
}

fn camera_at(t: f32) -> Camera3d {
    let a = t * 0.15;
    let eye = Vec3::new(a.cos() * 700.0, 30.0, a.sin() * 700.0);
    let look = Vec3::new((a + 0.4).cos() * 500.0, 0.0, (a + 0.4).sin() * 500.0);
    Camera3d {
        fov_y: 55f32.to_radians(),
        far: 3000.0,
        ..Camera3d::look_at(eye, look)
    }
}

fn light() -> DirectionalLight {
    DirectionalLight {
        direction: Vec3::new(-0.5, -0.8, -0.35),
        shadows: false,
        ..DirectionalLight::default()
    }
}

struct App {
    o: Options,
    window: Option<Arc<Window>>,
    renderer: Option<WindowRenderer>,
    ground: Option<se_render::ModelId>,
    start: Option<Instant>,
    frames: u32,
    worst: Duration,
    last: Option<Instant>,
    dynamic: Option<DynamicResolution>,
    scale_sum: f32,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("SimpleEngine — forêt d'un million d'arbres")
            .with_inner_size(winit::dpi::PhysicalSize::new(self.o.size.0, self.o.size.1));
        let result = (|| -> Result<()> {
            let window = Arc::new(el.create_window(attrs)?);
            let mut renderer = WindowRenderer::new(window.clone())?;
            renderer.set_vsync(self.o.vsync);
            println!("GPU : {}", renderer.gpu().adapter_summary());
            let t = Instant::now();
            for (model, instances, settings) in fields(&self.o)? {
                renderer.add_field(&model, instances, settings)?;
            }
            self.ground =
                Some(renderer.load_model(&ModelData::plane(4000.0, [0.35, 0.42, 0.22, 1.0]))?);
            println!(
                "{} arbres préparés en {:.2} s",
                self.o.count,
                t.elapsed().as_secs_f32()
            );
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
                let (Some(r), Some(ground)) = (&mut self.renderer, self.ground) else {
                    return;
                };
                let now = Instant::now();
                let start = *self.start.get_or_insert(now);
                let t = now.duration_since(start).as_secs_f32();
                let ground = [ModelInstance::new(ground, Mat4::IDENTITY)];
                let mut upscaling = self.o.upscaling;
                if let Some(dr) = &mut self.dynamic {
                    if let Some(last) = self.last {
                        dr.update((now - last).as_secs_f32() * 1000.0);
                    }
                    upscaling = Upscaling::fsr(dr.scale);
                }
                if t > 2.0 {
                    self.scale_sum += upscaling.render_size((1000, 1000)).0 as f32 / 1000.0;
                }
                let camera = camera_at(t);
                let grass = [nature_grass(&camera)];
                let sky = nature_sky(t);
                let frame = Frame3d {
                    light: if self.o.nature { sky.light() } else { light() },
                    sky: self.o.nature.then_some(sky),
                    grass: if self.o.nature { &grass } else { &[] },
                    upscaling,
                    ..Frame3d::new(camera, &ground)
                };
                match r.render_3d(&frame) {
                    Ok(FrameStatus::Presented) => {
                        // Les 2 premières secondes (streaming initial) ne comptent pas.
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
                        w.set_title(&format!(
                            "SimpleEngine — {} arbres — {fps:.0} FPS",
                            self.o.count
                        ));
                    }
                }
                if t >= self.o.seconds + 2.0 {
                    let fps = self.frames as f32 / (t - 2.0);
                    let stats = r.renderer_3d().map(|t| t.massive().stats());
                    println!(
                        "{} arbres : {fps:.1} FPS en moyenne sur {:.0} s, pire image {:.1} ms, échelle de rendu moyenne {:.2}",
                        self.o.count,
                        t - 2.0,
                        self.worst.as_secs_f64() * 1000.0,
                        self.scale_sum / self.frames.max(1) as f32
                    );
                    if let Ok(s) = stats {
                        println!("{s:?}");
                    }
                    if let Ok(counts) = r.massive_visible_counts() {
                        println!("dessinés [LOD0, LOD1, imposteurs] : {counts:?}");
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
        for (model, instances, settings) in fields(&o)? {
            r.add_field(&model, instances, settings)?;
        }
        let ground = r.load_model(&ModelData::plane(4000.0, [0.35, 0.42, 0.22, 1.0]))?;
        let ground = [ModelInstance::new(ground, Mat4::IDENTITY)];
        let camera = camera_at(0.0);
        let grass = [nature_grass(&camera)];
        let sky = nature_sky(0.0);
        let frame = Frame3d {
            light: if o.nature { sky.light() } else { light() },
            sky: o.nature.then_some(sky),
            grass: if o.nature { &grass } else { &[] },
            upscaling: o.upscaling,
            ..Frame3d::new(camera, &ground)
        };
        // Quelques images d'abord : le streaming envoie les cellules par lots.
        for _ in 0..4 {
            r.render_3d(&frame)?;
        }
        let image = r.render_3d(&frame)?;
        std::fs::write(png, image.to_png()?)?;
        println!(
            "dessinés [LOD0, LOD1, imposteurs] : {:?}",
            r.massive_visible_counts()?
        );
        println!("image écrite : {png}");
        return Ok(());
    }
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let dynamic = o.dynamic.map(DynamicResolution::for_fps);
    let mut app = App {
        o,
        dynamic,
        scale_sum: 0.0,
        window: None,
        renderer: None,
        ground: None,
        start: None,
        frames: 0,
        worst: Duration::ZERO,
        last: None,
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}
