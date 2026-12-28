//! Coût des phases 197 et 198 : une rivière de 1 km calme puis en crue, mille ans de vallée, un
//! pays de roche de 4 km. Chaque pays naît d'une phrase, par MCP, puis se dessine sans fenêtre.
//!
//! ```text
//! cargo run --release -p client --example banc_pays -- DOSSIER [riviere|roches|detail] [LARGEURxHAUTEUR] [images] [mot]
//! ```
//!
//! Pour la rivière, le même point de vue est dessiné avec puis sans son eau calculée : la
//! différence est son prix par image. Pour un pays de roche, la comparaison se fait avec un sol
//! plat et nu, vu du même endroit : la lumière à l'écran coûte aussi quand il n'y a aucun relief.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, anyhow};
use client::view3d::{SceneModels, with_offscreen_frame};
use glam::{Vec2, Vec3, Vec3Swizzles};
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::prelude::{Entity, With};
use se_ecs::{Camera3d, LiquidFlow, Model3d, Transform3d};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::{OffscreenRenderer, PostSettings, Quality, RenderError};
use se_terrain::Terrain;
use serde_json::{Value, json};

/// Cube d'un mètre : le sol plat de comparaison.
const CUBE: &str = "models/building/cube.glb";
/// Images avant la mesure.
const WARMUP: u32 = 90;

struct Bench {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    root: PathBuf,
    size: (u32, u32),
    frames: u32,
    post: PostSettings,
}

impl Bench {
    fn new(root: &Path, size: (u32, u32), frames: u32) -> Result<Self> {
        std::fs::create_dir_all(root)?;
        let cube = root.join(CUBE);
        std::fs::create_dir_all(cube.parent().context("dossier du cube")?)?;
        let ours = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        std::fs::copy(ours.join(CUBE), cube)?;
        let mut engine = Engine::new(20.0)?;
        se_physics::register_physics_components(&mut engine.registry)?;
        se_physics::register_physics3d_components(&mut engine.registry)?;
        se_terrain::install_terrain_solids(&mut engine, root.to_owned())?;
        se_liquid::install_liquids(&mut engine);
        se_physics::install_physics3d(&mut engine, se_physics::Physics3dConfig::default())?;
        Ok(Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            root: root.to_owned(),
            size,
            frames,
            post: PostSettings::preset(Quality::High),
        })
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value> {
        let (request, rx) = McpRequest::new("banc", tool, args);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.root,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        let reply = rx.blocking_recv()?.map_err(|e| anyhow!("{tool} : {e}"))?;
        let value = reply.into_iter().find_map(|c| match c {
            ToolContent::Json(v) => Some(v),
            ToolContent::Text(t) => serde_json::from_str(&t).ok(),
            ToolContent::Png(_) => None,
        });
        Ok(value.unwrap_or_default())
    }

    /// Fait vivre le monde et rend le temps d'un tick : médiane et 95e centile (ms).
    fn ticks(&mut self, count: u32) -> (f64, f64) {
        let mut spent: Vec<f64> = (0..count)
            .map(|_| {
                let start = Instant::now();
                self.engine.tick();
                start.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        spent.sort_by(f64::total_cmp);
        let at = |part: usize| spent.get(spent.len() * part / 100).copied();
        (at(50).unwrap_or_default(), at(95).unwrap_or_default())
    }

    /// Dessine `view` et imprime le temps de la carte et de ses passes. `live` : le monde avance.
    fn draw(&mut self, name: &str, view: &Value, live: bool) -> Result<f64> {
        let point = |key: &str| -> Result<Vec3> {
            serde_json::from_value(view[key].clone()).with_context(|| format!("vue sans {key}"))
        };
        let (eye, target) = (point("eye")?, point("look_at")?);
        let world = &mut self.engine.world;
        let camera = (world.query_filtered::<Entity, With<Camera3d>>())
            .iter(world)
            .next()
            .unwrap_or_else(|| world.spawn(Camera3d::default()).id());
        world.entity_mut(camera).insert(Transform3d {
            translation: eye,
            ..Transform3d::default()
        });
        if let Some(mut lens) = world.get_mut::<Camera3d>(camera) {
            lens.target = Some(target);
        }
        let mut renderer = OffscreenRenderer::new(self.size.0, self.size.1)?;
        let mut models = SceneModels::new(self.root.clone());
        let post = self.post.clone();
        let (mut gpu, mut cpu) = (0.0, 0.0);
        let mut passes: Vec<(String, f64)> = Vec::new();
        for frame in 0..WARMUP + self.frames {
            if live && frame % 3 == 0 {
                self.engine.tick();
            }
            with_offscreen_frame(
                &mut renderer,
                self.size,
                &mut self.engine,
                &mut models,
                |r, f| {
                    let mut f = f.clone();
                    f.post = post.clone();
                    f.time = frame as f32 / 60.0;
                    r.draw_3d(&f)?;
                    Ok::<_, RenderError>(())
                },
            )?;
            renderer.gpu().wait_idle()?;
            if frame < WARMUP {
                continue;
            }
            let profile = renderer.renderer_3d()?.profile();
            gpu += f64::from(profile.gpu_ms);
            cpu += f64::from(profile.cpu_ms);
            for pass in &profile.passes {
                match passes.iter_mut().find(|(n, _)| *n == pass.name) {
                    Some(known) => known.1 += f64::from(pass.ms),
                    None => passes.push((pass.name.clone(), f64::from(pass.ms))),
                }
            }
        }
        let n = f64::from(self.frames);
        println!(
            "{name} : carte {:.2} ms, processeur {:.2} ms",
            gpu / n,
            cpu / n
        );
        passes.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (pass, ms) in passes.iter().take(6) {
            println!("  {:7.3} ms  {pass}", ms / n);
        }
        Ok(gpu / n)
    }
}

fn river(mut b: Bench) -> Result<()> {
    let start = Instant::now();
    let made = b.call("river_create", json!({ "seed": 3, "confirm": true }))?;
    println!("rivière créée en {:.1} s", start.elapsed().as_secs_f64());
    let bend = made["suggested_screenshots"][1].clone();
    // Dix minutes au plus pour trouver son cours, puis elle se fige.
    b.ticks(20 * 240);
    let (middle, high) = b.ticks(200);
    println!("rivière calme : tick {middle:.3} ms (95 % sous {high:.3})");
    let calm = b.draw("rivière calme", &bend, true)?;
    b.call("river_flood", json!({ "strength": 3, "minutes": 3 }))?;
    b.ticks(20 * 60);
    let (middle, high) = b.ticks(400);
    println!("rivière en crue : tick {middle:.3} ms (95 % sous {high:.3}), visé 0,5");
    let flood = b.draw("rivière en crue", &bend, true)?;
    let world = &mut b.engine.world;
    let water: Vec<Entity> = (world.query_filtered::<Entity, With<LiquidFlow>>())
        .iter(world)
        .collect();
    for entity in water {
        world.despawn(entity);
    }
    let dry = b.draw("sans son eau", &bend, false)?;
    println!(
        "prix de la rivière par image : calme {:.2} ms, en crue {:.2} ms, visé 1",
        calm - dry,
        flood - dry
    );
    let start = Instant::now();
    b.call("river_age", json!({ "years": 1000 }))?;
    println!(
        "mille ans, relief et scène refaits : {:.1} s, visé 20",
        start.elapsed().as_secs_f64()
    );
    Ok(())
}

/// `only` : un mot de la phrase (« canyon »), vide pour les trois.
/// Devant le plus gros bloc à moins de 250 m du pied de la paroi, même seul en plein relief :
/// `rock_create` ne propose pas ce point de vue, mais un joueur s'y arrête.
fn before_a_block(terrain: &Terrain, close: &Value) -> Result<Option<Value>> {
    let point = |key: &str| -> Result<Vec2> {
        let at: Vec3 = serde_json::from_value(close[key].clone())?;
        Ok(at.xz())
    };
    // La vue de près se tient 5 m devant le pied et regarde 4 m derrière lui.
    let foot = point("eye")?.lerp(point("look_at")?, 5.0 / 9.0);
    let around = |at: Vec2| {
        (terrain.rocks.iter())
            .filter(|o| at.distance(o.at.xz()) < 12.0)
            .map(|o| o.size)
            .sum::<f32>()
    };
    let block = (terrain.rocks.iter())
        .filter(|b| foot.distance(b.at.xz()) < 250.0)
        .max_by(|a, b| (around(a.at.xz()) + a.size).total_cmp(&(around(b.at.xz()) + b.size)));
    Ok(block.map(|b| {
        let here = b.at.xz();
        let down = (terrain.heights.normal_at(here.x, here.y).xz()).normalize_or(Vec2::Y);
        let stand = here + down * (b.size + 6.0);
        let ground = terrain.height_at(stand.x, stand.y).max(terrain.water_level);
        json!({
            "eye": [stand.x, ground + 1.7, stand.y],
            "look_at": [b.at.x, b.at.y + 1.0, b.at.z],
        })
    }))
}

fn rocks(mut b: Bench, only: &str) -> Result<()> {
    for said in [
        "une vallée de montagne avec une falaise en strates",
        "un canyon de grès dans le désert",
        "éboulis sous un sommet de granite",
    ]
    .into_iter()
    .filter(|said| said.contains(only))
    {
        let start = Instant::now();
        let made = b.call(
            "rock_create",
            json!({ "description": said, "size": 4000, "confirm": true }),
        )?;
        println!(
            "\n« {said} », 4 km : {:.1} s, visé 60 ; {} blocs",
            start.elapsed().as_secs_f64(),
            made["rock"]["blocks"]
        );
        let mut views = [("de près", 0), ("à 100 m", 1), ("de loin", 2)]
            .map(|(name, k)| (name, made["suggested_screenshots"][k].clone()))
            .to_vec();
        let file = made["path"].as_str().context("pays sans chemin")?;
        if let Some(view) = before_a_block(&Terrain::load(&b.root.join(file))?, &views[0].1)? {
            println!("devant un bloc : {view}");
            views.push(("devant un bloc", view));
        }
        let mut full = Vec::new();
        for (name, view) in &views {
            full.push(b.draw(name, view, false)?);
        }
        // La même vue sur un sol plat et nu : ce que coûte une image sans aucun relief.
        let world = &mut b.engine.world;
        let pieces: Vec<(Entity, bool)> = (world.query::<(Entity, &Model3d)>())
            .iter(world)
            .map(|(entity, model)| (entity, model.model.contains("/rocks_")))
            .collect();
        // D'abord sans les parois et les blocs, pour savoir d'où vient le prix.
        for (entity, _) in pieces.iter().filter(|(_, rock)| *rock) {
            world.despawn(*entity);
        }
        for (name, view) in views
            .iter()
            .filter(|(name, _)| name.contains("près") || name.contains("bloc"))
        {
            b.draw(&format!("{name}, sans parois ni blocs"), view, false)?;
        }
        let world = &mut b.engine.world;
        for (entity, _) in pieces.iter().filter(|(_, rock)| !rock) {
            world.despawn(*entity);
        }
        for ((name, view), full) in views.iter().zip(full) {
            let height = view["look_at"][1].as_f64().unwrap_or(0.0) as f32;
            let world = &mut b.engine.world;
            let ground = Transform3d {
                translation: Vec3::Y * height,
                scale: Vec3::new(8000.0, 0.1, 8000.0),
                ..Transform3d::default()
            };
            let flat = world.spawn((ground, Model3d::new(CUBE))).id();
            let bare = b.draw(&format!("{name}, sol plat"), view, false)?;
            b.engine.world.despawn(flat);
            println!("prix du pays {name} : {:.2} ms, visé 2", full - bare);
        }
    }
    Ok(())
}

/// D'où vient le prix devant un bloc : la même vue, une technique coupée à la fois, puis un quart des
/// pixels (ce qui ne baisse pas vient des triangles), puis un mur plat à la même distance.
fn detail(mut b: Bench) -> Result<()> {
    for said in [
        "une vallée de montagne avec une falaise en strates",
        "un canyon de grès dans le désert",
    ] {
        let made = b.call(
            "rock_create",
            json!({ "description": said, "size": 4000, "confirm": true }),
        )?;
        println!("\n« {said} »");
        let close = &made["suggested_screenshots"][0];
        let file = made["path"].as_str().context("pays sans chemin")?;
        // Le point de vue le plus cher : devant un bloc, au fond du relief.
        let view = before_a_block(&Terrain::load(&b.root.join(file))?, close)?
            .unwrap_or_else(|| close.clone());
        let high = b.post.clone();
        b.draw("tel quel", &view, false)?;
        for (name, cut) in [
            (
                "sans rebonds tracés",
                (|p| p.ray_tracing.bounce_light = false) as fn(&mut PostSettings),
            ),
            ("sans reflets tracés", |p| {
                p.ray_tracing.reflections = false
            }),
            ("sans ombres tracées", |p| p.ray_tracing.shadows = false),
            ("sans aucun rayon", |p| p.ray_tracing.enabled = false),
            ("un rayon d'ombre au lieu de deux", |p| {
                p.ray_tracing.shadow_samples = 1;
            }),
            ("sans débruitage", |p| p.ray_tracing.denoise = false),
            ("sans Lueur", |p| p.lueur.enabled = false),
            ("sans ombres de contact", |p| {
                p.contact_shadows.enabled = false;
            }),
            ("sans passe de profondeur", |p| {
                p.culling.depth_first = false;
            }),
            ("triangles plus gros", |p| p.culling.lod_error_px = 4.0),
        ] {
            cut(&mut b.post);
            b.draw(name, &view, false)?;
            b.post = high.clone();
        }
        let size = b.size;
        b.size = (size.0 / 2, size.1 / 2);
        b.draw("un quart des pixels", &view, false)?;
        b.size = size;
        let world = &mut b.engine.world;
        let pieces: Vec<Entity> = (world.query_filtered::<Entity, With<Model3d>>())
            .iter(world)
            .collect();
        for entity in pieces {
            world.despawn(entity);
        }
        let point = |key: &str| -> Result<Vec3> { Ok(serde_json::from_value(view[key].clone())?) };
        let (eye, target) = (point("eye")?, point("look_at")?);
        let away = target - eye;
        let wall = Transform3d {
            translation: target,
            rotation: Vec3::new(0.0, away.x.atan2(away.z).to_degrees(), 0.0),
            scale: Vec3::new(400.0, 400.0, 0.1),
            ..Transform3d::default()
        };
        let wall = world.spawn((wall, Model3d::new(CUBE))).id();
        b.draw("mur plat à la place", &view, false)?;
        b.engine.world.despawn(wall);
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().context("dossier attendu")?);
    let what = args.next().unwrap_or_default();
    let size = args.next().unwrap_or_else(|| "1920x1080".to_owned());
    let (w, h) = size.split_once('x').context("LARGEURxHAUTEUR attendu")?;
    let size = (w.parse()?, h.parse()?);
    let frames = args.next().map_or(Ok(240), |n| n.parse())?;
    let only = args.next().unwrap_or_default();
    if what == "detail" {
        return detail(Bench::new(&out.join("roches"), size, frames)?);
    }
    if what != "roches" {
        river(Bench::new(&out.join("riviere"), size, frames)?)?;
    }
    if what != "riviere" {
        rocks(Bench::new(&out.join("roches"), size, frames)?, &only)?;
    }
    Ok(())
}
