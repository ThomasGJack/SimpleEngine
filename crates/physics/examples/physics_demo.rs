//! Démo phase 15 : 500 objets physiques qui tombent dans un bac, à 20 Hz.
//!
//! ```text
//! cargo run --release -p se_physics --example physics_demo -- [--scene F.sescene] [--shots DOSSIER] [--ticks N]
//! ```
//!
//! - `--scene` : écrit la scène de départ (500 objets) pour `cargo run -p client -- F.sescene`.
//! - `--shots` : rend des captures hors écran (GPU) aux ticks 0, 20, 60 et final.
//! - Affiche le temps de calcul moyen par tick et l'empreinte de l'état final.

#[path = "../tests/common/mod.rs"]
mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use glam::Vec2;
use se_core::{Engine, save_scene, scene_to_string};
use se_ecs::{Sprite, Transform};
use se_render::{Camera2d, ImageData, OffscreenRenderer, Sprite as DrawSprite, TextureId};

const OBJECTS: usize = 500;

fn main() -> Result<()> {
    let mut scene_out = None;
    let mut shots = None;
    let mut ticks: u64 = 400;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--scene" => {
                scene_out = Some(PathBuf::from(
                    args.next().context("--scene attend un fichier")?,
                ))
            }
            "--shots" => {
                shots = Some(PathBuf::from(
                    args.next().context("--shots attend un dossier")?,
                ))
            }
            "--ticks" => ticks = args.next().context("--ticks attend un nombre")?.parse()?,
            other => bail!(
                "option « {other} » inconnue ; options : --scene F, --shots DOSSIER, --ticks N"
            ),
        }
    }

    let mut engine = common::engine();
    common::spawn_bin(&mut engine, OBJECTS, 42);
    if let Some(path) = &scene_out {
        save_scene(&mut engine.world, &engine.registry, path)?;
        println!("scène de départ écrite : {}", path.display());
    }

    let mut shooter = match &shots {
        Some(dir) => {
            std::fs::create_dir_all(dir)?;
            Some(Shooter::new(dir.clone())?)
        }
        None => None,
    };
    let capture_at = [0, 20, 60, ticks];
    let mut total = std::time::Duration::ZERO;
    for tick in 0..=ticks {
        if capture_at.contains(&tick)
            && let Some(s) = shooter.as_mut()
        {
            s.capture(&mut engine, tick)?;
        }
        if tick == ticks {
            break;
        }
        let start = Instant::now();
        engine.tick();
        total += start.elapsed();
    }
    let per_tick = total / ticks.max(1) as u32;
    let state = scene_to_string(&mut engine.world, &engine.registry)?;
    let fingerprint = state.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    println!(
        "{OBJECTS} objets, {ticks} ticks à 20 Hz : {per_tick:?} par tick (budget 50 ms) ; empreinte de l'état final : {fingerprint:016x}"
    );
    Ok(())
}

struct Shooter {
    dir: PathBuf,
    renderer: OffscreenRenderer,
    textures: HashMap<String, TextureId>,
    assets: PathBuf,
}

impl Shooter {
    fn new(dir: PathBuf) -> Result<Self> {
        let mut renderer = OffscreenRenderer::new(960, 720)?;
        renderer.sprites_mut().clear_color = [0.09, 0.09, 0.1, 1.0];
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        Ok(Self {
            dir,
            renderer,
            textures: HashMap::new(),
            assets,
        })
    }

    fn capture(&mut self, engine: &mut Engine, tick: u64) -> Result<()> {
        let mut query = engine.world.query::<(&Transform, &Sprite)>();
        let mut sprites = Vec::new();
        for (t, s) in query.iter(&engine.world) {
            let texture = match self.textures.get(&s.image) {
                Some(id) => *id,
                None => {
                    let image = ImageData::from_png_file(self.assets.join(&s.image))?;
                    let id = self.renderer.load_texture(&image)?;
                    self.textures.insert(s.image.clone(), id);
                    id
                }
            };
            let mut sprite = DrawSprite::new(texture, t.translation, s.size * t.scale);
            sprite.rotation = t.rotation;
            sprite.color = s.color;
            sprites.push(sprite);
        }
        let camera = Camera2d::new(Vec2::new(0.0, 12.5), 32.0);
        let image = self.renderer.render(&camera, &sprites)?;
        let path = self.dir.join(format!("physique_tick_{tick:03}.png"));
        std::fs::write(&path, image.to_png()?)?;
        println!("capture : {}", path.display());
        Ok(())
    }
}
