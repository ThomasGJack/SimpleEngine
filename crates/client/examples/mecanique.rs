//! Mécanique visible d'une voiture : images d'un studio clair, et coût de chaque vue (phase 183).
//!
//! ```text
//! cargo run --release -p client --example mecanique -- --images plan.json dossier [LxH]
//! cargo run --release -p client --example mecanique -- --banc [images] [LxH]
//! ```
//!
//! `SE_DETAIL=1` ajoute à `--banc` la durée moyenne de chaque passe ; `SE_SEULE=100` ne mesure que
//! les scènes dont le nom contient ce texte ; `SE_MODELE=autre.glb` donne un autre modèle aux voitures.
//!
//! `plan.json` est une liste de vues : `{"name": "boite", "car": "propulsion" ou un .glb, "rpm":
//! 900, "gear": 3, "gas": 0.2, "kmh": 40, "steer": 0, "equipment": {…}, "mechanics": {…}, "eye":
//! [x, y, z], "at": [x, y, z], "fov": 35, "seconds": 1, "film": 0}`. `film` : nombre d'images
//! écrites à la suite, à 60 par seconde ; pendant le film, l'œil tourne de `orbit` degrés autour de
//! `at`, et `open` écarte peu à peu les pièces. `engine` : moteur décrit d'une phrase, posé dans la
//! voiture, ou montré seul avec `"alone": true` (phase 219).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use client::flag_view::DisplayClock;
use client::view3d::{SceneModels, with_offscreen_frame};
use glam::{Quat, Vec3};
use se_core::Engine;
use se_ecs::prelude::Entity;
use se_ecs::world::World;
use se_ecs::{Camera3d, Environment, Material3d, Model3d, Transform3d, Weather};
use se_render::{OffscreenRenderer, PostSettings, Quality, RenderError};
use se_vehicle::block::{describe_engine, stand_path};
use se_vehicle::file::VehicleType;
use se_vehicle::{
    Vehicle, VehicleEquipment, VehicleKind, VehicleLights, VehicleMechanics, VehicleState,
};
use serde::Deserialize;
use serde_json::{Value, json};

const FPS: f64 = 60.0;

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Shot {
    name: String,
    /// Voiture réaliste du moteur.
    car: String,
    /// Moteur décrit d'une phrase.
    engine: Option<String>,
    /// Montre ce moteur sans voiture.
    alone: bool,
    /// Modèle `.glb` à la place du sien.
    model: Option<String>,
    rpm: f32,
    gear: i8,
    gas: f32,
    kmh: f32,
    /// Écart de vitesse entre les roues droite et gauche (0 : ligne droite).
    split: f32,
    steer: f32,
    equipment: Value,
    mechanics: VehicleMechanics,
    eye: Vec3,
    at: Vec3,
    fov: f32,
    seconds: f64,
    film: u32,
    /// Tour de l'œil pendant le film (degrés).
    orbit: f32,
    /// Les pièces s'écartent pendant le film.
    open: bool,
}

impl Default for Shot {
    fn default() -> Self {
        Self {
            name: "vue".into(),
            car: "propulsion".into(),
            engine: None,
            alone: false,
            model: None,
            rpm: 861.0,
            gear: 0,
            gas: 0.0,
            kmh: 0.0,
            split: 0.0,
            steer: 0.0,
            equipment: json!({}),
            mechanics: VehicleMechanics::default(),
            eye: Vec3::new(3.5, 1.6, -4.0),
            at: Vec3::new(0.0, 0.5, -0.6),
            fov: 35.0,
            seconds: 0.5,
            film: 0,
            orbit: 0.0,
            open: false,
        }
    }
}

fn studio(world: &mut World) -> Entity {
    world.spawn(Environment {
        time_of_day: 10.5,
        weather: Weather::Cloudy,
        ..Environment::default()
    });
    for (at, size, unlit) in [
        (Vec3::new(0.0, -0.5, 0.0), Vec3::new(60.0, 1.0, 60.0), false),
        (Vec3::new(0.0, 14.0, 30.0), Vec3::new(60.0, 30.0, 0.5), true),
        (
            Vec3::new(0.0, 14.0, -30.0),
            Vec3::new(60.0, 30.0, 0.5),
            true,
        ),
        (Vec3::new(30.0, 14.0, 0.0), Vec3::new(0.5, 30.0, 60.0), true),
        (
            Vec3::new(-30.0, 14.0, 0.0),
            Vec3::new(0.5, 30.0, 60.0),
            true,
        ),
    ] {
        let material: Material3d = serde_json::from_value(if unlit {
            json!({ "shading": "unlit", "base_color": [0.52, 0.56, 0.56, 1] })
        } else {
            json!({ "base_color": [0.32, 0.34, 0.34, 1], "roughness": 0.8 })
        })
        .unwrap_or_default();
        world.spawn((
            Transform3d {
                translation: at,
                scale: size,
                ..Transform3d::default()
            },
            Model3d::new("@cube"),
            material,
        ));
    }
    world
        .spawn((Camera3d::default(), Transform3d::default()))
        .id()
}

fn car(world: &mut World, assets: &Path, shot: &Shot, at: Vec3) -> Result<Entity> {
    let kind = VehicleType::preset(&shot.car).map_err(anyhow::Error::msg)?;
    let file = match &shot.model {
        Some(model) => model.clone(),
        None => format!("models/{}.glb", shot.car),
    };
    let path = assets.join(&file);
    // Le modèle d'une version précédente du moteur ne vaut rien.
    if shot.model.is_none() {
        let glb = kind.default_glb();
        if std::fs::read(&path).ok().as_ref() != Some(&glb) {
            std::fs::create_dir_all(path.parent().context("dossier")?)?;
            std::fs::write(&path, glb)?;
        }
    }
    let up = kind.params.real_car().map_or(0.5, |p| p.ride_height);
    let place = at + Vec3::Y * up;
    let mut vehicle = Vehicle::new(VehicleKind::Car);
    vehicle.type_name.clone_from(&shot.car);
    vehicle.params = kind.params;
    Ok(world
        .spawn((
            Transform3d {
                translation: place,
                ..Transform3d::default()
            },
            Model3d::new(file),
            vehicle,
            VehicleState::default(),
            VehicleLights {
                running: true,
                ..VehicleLights::default()
            },
        ))
        .id())
}

/// Ce que la conduite donnerait à cet instant.
fn drive(world: &mut World, car: Entity, shot: &Shot) -> Result<()> {
    let radius = (world.get::<Vehicle>(car))
        .and_then(|v| v.params.real_car())
        .map_or(0.3, |p| p.wheel_radius);
    if let Some(mut s) = world.get_mut::<VehicleState>(car) {
        s.car.rpm = shot.rpm;
        s.car.gear = shot.gear;
        s.car.gas = shot.gas;
        s.steer = shot.steer;
        // Le sol défile sous elle : les pneus ne patinent pas.
        s.speed = shot.kmh / 3.6;
        s.velocity = Vec3::NEG_Z * s.speed;
        let spin = shot.kmh / 3.6 / radius;
        let (left, right) = (spin * (1.0 - shot.split), spin * (1.0 + shot.split));
        s.car.wheel_speed = [left, right, left, right];
    }
    let plain = VehicleEquipment::default();
    let asked = shot.equipment.as_object().context("equipment : un objet")?;
    let own = plain.merged(asked).map_err(anyhow::Error::msg)?;
    world.entity_mut(car).insert((
        own,
        shot.mechanics
            .clone()
            .checked()
            .map_err(anyhow::Error::msg)?,
    ));
    Ok(())
}

fn look(world: &mut World, camera: Entity, shot: &Shot) {
    let ahead = (shot.at - shot.eye).normalize_or(Vec3::NEG_Z);
    if let Some(mut t) = world.get_mut::<Transform3d>(camera) {
        t.translation = shot.eye;
        t.rotation = Vec3::new(
            ahead.y.asin().to_degrees(),
            (-ahead.x).atan2(-ahead.z).to_degrees(),
            0.0,
        );
    }
    if let Some(mut c) = world.get_mut::<Camera3d>(camera) {
        c.fov = shot.fov;
        c.near = 0.05;
    }
}

struct Studio {
    renderer: OffscreenRenderer,
    size: (u32, u32),
    assets: PathBuf,
    post: PostSettings,
}

impl Studio {
    fn new(size: (u32, u32)) -> Result<Self> {
        let assets = std::env::temp_dir().join("se-mecanique");
        std::fs::create_dir_all(assets.join("models"))?;
        let mut post = PostSettings::preset(Quality::High);
        if std::env::var("SE_POST").as_deref() == Ok("low") {
            post = PostSettings::preset(Quality::Low);
        }
        Ok(Self {
            renderer: OffscreenRenderer::new(size.0, size.1).context("pas de GPU")?,
            size,
            assets,
            post,
        })
    }

    fn frame(
        &mut self,
        engine: &mut Engine,
        models: &mut SceneModels,
        time: f64,
        out: Option<&Path>,
    ) -> Result<()> {
        engine.world.insert_resource(DisplayClock(time));
        let post = self.post.clone();
        let image = with_offscreen_frame(&mut self.renderer, self.size, engine, models, |r, f| {
            let mut f = f.clone();
            f.post = post;
            f.time = time as f32;
            if out.is_some() {
                return r.render_3d(&f).map(Some);
            }
            r.draw_3d(&f)?;
            Ok::<_, RenderError>(None)
        })?;
        if let (Some(image), Some(out)) = (image, out) {
            std::fs::write(out, image.to_png()?)?;
        }
        Ok(())
    }

    fn shoot(&mut self, shot: &Shot, dir: &Path) -> Result<()> {
        let mut engine = Engine::new(20.0)?;
        let camera = studio(&mut engine.world);
        let car = car(&mut engine.world, &self.assets, shot, Vec3::ZERO)?;
        if let Some(phrase) = &shot.engine {
            let block = describe_engine(phrase, None).map_err(anyhow::Error::msg)?;
            if shot.alone {
                engine.world.despawn(car);
                let model = Model3d::new(stand_path(&block.engine, true));
                engine.world.spawn((Transform3d::default(), model));
            } else {
                engine.world.entity_mut(car).insert(block.engine);
            }
        }
        look(&mut engine.world, camera, shot);
        if !shot.alone {
            drive(&mut engine.world, car, shot)?;
        }
        let mut models = SceneModels::new(self.assets.clone());
        // Pas courts : la mécanique suit, peu d'images suffisent au lissage.
        let warm = ((shot.seconds * FPS) as u32).max(1);
        for i in 0..warm {
            self.frame(&mut engine, &mut models, f64::from(i) / FPS, None)?;
        }
        let end = f64::from(warm) / FPS;
        if shot.film == 0 {
            let out = dir.join(format!("{}.png", shot.name));
            return self.frame(&mut engine, &mut models, end, Some(&out));
        }
        for i in 0..shot.film {
            let out = dir.join(format!("{}_{i:04}.png", shot.name));
            let done = i as f32 / (shot.film - 1).max(1) as f32;
            let done = done * done * (3.0 - 2.0 * done);
            let mut now = shot.clone();
            now.eye = shot.at
                + Quat::from_rotation_y((shot.orbit * done).to_radians()) * (shot.eye - shot.at);
            if shot.open {
                now.mechanics.exploded = done;
            }
            look(&mut engine.world, camera, &now);
            if !shot.alone {
                drive(&mut engine.world, car, &now)?;
            }
            self.frame(
                &mut engine,
                &mut models,
                end + f64::from(i) / 60.0,
                Some(&out),
            )?;
        }
        Ok(())
    }

    /// Durée d'une image (ms), processeur et GPU : médiane de `n`.
    fn cost(&mut self, cars: usize, shot: &Shot, n: u32) -> Result<(f64, f64)> {
        let mut engine = Engine::new(20.0)?;
        let camera = studio(&mut engine.world);
        let side = (cars as f32).sqrt().ceil() as usize;
        for i in 0..cars {
            let at = Vec3::new((i % side) as f32 * 2.6, 0.0, (i / side) as f32 * 5.4);
            let at = at - Vec3::new((side - 1) as f32 * 1.3, 0.0, 0.0);
            let car = car(&mut engine.world, &self.assets, shot, at)?;
            drive(&mut engine.world, car, shot)?;
        }
        look(&mut engine.world, camera, shot);
        let mut models = SceneModels::new(self.assets.clone());
        let (mut cpu, mut gpu) = (Vec::new(), Vec::new());
        // Une passe peut manquer sur une image : son temps compte alors pour rien.
        let mut steps: BTreeMap<(&str, String), f64> = BTreeMap::new();
        for i in 0..90 + n {
            let start = Instant::now();
            self.frame(&mut engine, &mut models, f64::from(i) / FPS, None)?;
            let spent = start.elapsed().as_secs_f64() * 1000.0;
            self.renderer.gpu().wait_idle()?;
            if i >= 90 {
                cpu.push(spent);
                let profile = self.renderer.renderer_3d()?.profile();
                gpu.push(f64::from(profile.gpu_ms));
                for (side, list) in [("CPU", &profile.cpu_stages), ("GPU", &profile.passes)] {
                    for step in list {
                        *steps.entry((side, step.name.clone())).or_default() +=
                            f64::from(step.ms) / f64::from(n);
                    }
                }
            }
        }
        if std::env::var_os("SE_DETAIL").is_some() {
            let profile = self.renderer.renderer_3d()?.profile();
            println!("  objets : {}", profile.instances);
            for ((side, name), ms) in steps.iter().filter(|s| *s.1 >= 0.005) {
                println!("  {side} {name:<30}{ms:>10.3}");
            }
        }
        let median = |mut v: Vec<f64>| {
            v.sort_by(f64::total_cmp);
            v.get(v.len() / 2).copied().unwrap_or_default()
        };
        Ok((median(cpu), median(gpu)))
    }
}

fn size(text: Option<&String>, plain: (u32, u32)) -> Result<(u32, u32)> {
    let Some(text) = text else { return Ok(plain) };
    let (w, h) = text.split_once('x').context("taille : LARGEURxHAUTEUR")?;
    Ok((w.parse()?, h.parse()?))
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--images") => {
            let plan = args.get(1).context("--images attend un plan .json")?;
            let dir = PathBuf::from(args.get(2).context("--images attend un dossier")?);
            std::fs::create_dir_all(&dir)?;
            let shots: Vec<Shot> = serde_json::from_str(&std::fs::read_to_string(plan)?)?;
            let mut studio = Studio::new(size(args.get(3), (1280, 720))?)?;
            for shot in &shots {
                studio.shoot(shot, &dir)?;
                println!("{}", shot.name);
            }
            Ok(())
        }
        Some("--banc") => {
            let n = args.get(1).map_or(Ok(240), |n| n.parse())?;
            let mut studio = Studio::new(size(args.get(2), (1920, 1080))?)?;
            println!("{}", studio.renderer.gpu().adapter_summary());
            let shut = Shot {
                model: std::env::var("SE_MODELE").ok(),
                rpm: 3000.0,
                gear: 3,
                kmh: 40.0,
                ..Shot::default()
            };
            let clear = Shot {
                equipment: json!({ "cutaway": true }),
                ..shut.clone()
            };
            let hood = Shot {
                equipment: json!({ "hood": 1.0 }),
                ..shut.clone()
            };
            let far = Shot {
                eye: Vec3::new(9.0, 6.0, -12.0),
                at: Vec3::new(0.0, 0.0, 4.0),
                ..shut.clone()
            };
            let ten = Shot {
                equipment: hood.equipment.clone(),
                ..far.clone()
            };
            let only = std::env::var("SE_SEULE").ok();
            println!("{:<34}{:>12}{:>12}", "scène", "CPU (ms)", "GPU (ms)");
            for (name, cars, shot) in [
                ("1 voiture fermée", 1, &shut),
                ("1 voiture transparente", 1, &clear),
                ("1 capot ouvert", 1, &hood),
                ("10 voitures fermées", 10, &far),
                ("10 capots ouverts", 10, &ten),
                ("100 voitures fermées", 100, &far),
            ] {
                if only.as_ref().is_some_and(|o| !name.contains(o.as_str())) {
                    continue;
                }
                let (cpu, gpu) = studio.cost(cars, shot, n)?;
                println!("{name:<34}{cpu:>12.3}{gpu:>12.3}");
            }
            Ok(())
        }
        _ => bail!("usage : mecanique --images plan.json dossier [LxH] | --banc [images] [LxH]"),
    }
}
