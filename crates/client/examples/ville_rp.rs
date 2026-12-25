//! Démo vitrine (phase 65) : une ville RP vivante et énorme.
//!
//! Tout est construit au lancement comme le ferait l'IA, par les outils MCP
//! (`city_generate`, `nav_build`, `crowd_spawn`, `set_time_of_day`, `set_render_quality`),
//! puis complété par la circulation de `se_populate` (voitures, feux, avions) :
//!
//! - une ville procédurale (rues, avenues, places, parcs, milliers de bâtiments en pièces
//!   de kit) entourée d'une forêt d'un million d'arbres (rendu massif de la phase 21) ;
//! - des milliers de piétons animés (chemin foule de la phase 33) qui marchent sur le
//!   navmesh (phase 28) vers les places et les magasins ;
//! - des magasins tenus (composant `Shop` de `se_gameplay`, prix dynamiques) ;
//! - des centaines de voitures qui roulent à droite, s'arrêtent aux feux et tournent aux
//!   carrefours ; des avions qui tournent au-dessus de la ville.
//!
//! ```text
//! cargo run --release -p client --example ville_rp
//! cargo run --release -p client --example ville_rp -- --bench 600
//! cargo run --release -p client --example ville_rp -- --offscreen --bench 100 --png ville.png
//! ```
//!
//! Options : `--city M` (côté de la ville en mètres, défaut 1000, limite de `city_generate` : 60 000 entités), `--walkers N` (défaut
//! 5000), `--cars N` (défaut 1500), `--planes N` (défaut 12), `--trees N` (défaut
//! 1 000 000), `--shops N` (défaut 60), `--hour H` (défaut 16.5), `--quality Q` (auto, low,
//! medium, high, ultra ; défaut auto), `--bench N` (mesure N images après la chauffe, écrit
//! `ville_rp_bench.json` puis quitte), `--offscreen`, `--size LxH`, `--vsync`,
//! `--out f.json`, `--png f.png` (hors écran : dernière image), `--seed S`.
//!
//! La nuit, les phares, les enseignes, les lampadaires et une lampe torche (vue de la rue) s'allument ; `--bench`
//! suit alors une voiture puis marche dans la rue, et le rapport donne le temps de chaque passe.
//!
//! Fenêtre : `C` ou `Espace` change de caméra (survol, poursuite d'une voiture, rue,
//! avion), Échap quitte. Les FPS et les compteurs sont dans le titre.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use client::view3d::{self, SceneModels};
use glam::Vec3;
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::prelude::{With, World};
use se_ecs::{
    Animator, Camera3d, CrowdStats, EntityId, LampKind, LocalTransform, Model3d, Name, Parent,
    PointLight, RenderInfo, Transform3d,
};
use se_gameplay::{Shop, ShopEntry};
use se_living_city::{LivingPlan, spawn_forest};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_nav::NavAgent;
use se_populate::{
    Aircraft, City, CityParams, Kit, Landmark, TrafficCar, TrafficParams, TrafficSim,
    install_traffic,
};
use se_render::{OffscreenRenderer, WindowRenderer};
use serde_json::{Value, json};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

/// Images de chauffe avant la mesure (modèles, shaders, imposteurs).
const WARMUP: u32 = 90;
/// Modèle des piétons (LOD _lod1/_lod2 trouvés seuls par le chemin foule).
const WALKER_MODEL: &str = "models/personnage_lod0.glb";
const CAR_MODEL: &str = "models/vehicles/car.glb";
const PLANE_MODEL: &str = "models/vehicles/plane.glb";
/// Assets du dépôt copiés dans le dossier de la démo.
const COPIED_ASSETS: [&str; 8] = [
    "models/personnage_lod0.glb",
    "models/personnage_lod1.glb",
    "models/personnage_lod2.glb",
    "models/chapeau.glb",
    "models/sac.glb",
    "models/vehicles/car.glb",
    "models/vehicles/plane.glb",
    "crowd.toml",
];
const CAR_COLORS: [[f32; 4]; 8] = [
    [0.92, 0.92, 0.94, 1.0],
    [0.08, 0.09, 0.11, 1.0],
    [0.72, 0.08, 0.07, 1.0],
    [0.10, 0.25, 0.62, 1.0],
    [0.45, 0.48, 0.52, 1.0],
    [0.85, 0.62, 0.10, 1.0],
    [0.12, 0.42, 0.22, 1.0],
    [0.95, 0.80, 0.15, 1.0],
];
/// Phares : 1500 lumens chacun, comme de vrais feux de croisement, un peu inclinés vers la route.
const HEADLIGHT_LUMENS: f32 = 1500.0;
/// Couleurs des tubes des enseignes.
const NEON_COLORS: [[f32; 3]; 4] = [
    [1.0, 0.18, 0.32],
    [0.15, 0.75, 1.0],
    [1.0, 0.62, 0.18],
    [0.45, 1.0, 0.4],
];

struct Options {
    city: f32,
    walkers: u32,
    cars: u32,
    planes: u32,
    trees: u32,
    shops: u32,
    hour: f32,
    quality: String,
    seed: u64,
    bench: Option<u32>,
    offscreen: bool,
    size: (u32, u32),
    vsync: bool,
    out: PathBuf,
    png: Option<PathBuf>,
    repo_assets: PathBuf,
}

impl Options {
    /// Heure où les lampes sont allumées.
    fn night(&self) -> bool {
        !(6.5..=19.5).contains(&self.hour)
    }
}

fn parse_options() -> Result<Options> {
    let mut o = Options {
        city: 1000.0,
        walkers: 5000,
        cars: 1500,
        planes: 12,
        trees: 1_000_000,
        shops: 60,
        hour: 16.5,
        quality: "auto".to_owned(),
        seed: 65,
        bench: None,
        offscreen: false,
        size: (1280, 720),
        vsync: false,
        out: PathBuf::from("ville_rp_bench.json"),
        png: None,
        repo_assets: PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets")),
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .with_context(|| format!("valeur manquante après « {arg} »"))
        };
        match arg.as_str() {
            "--city" => o.city = value()?.parse().context("--city : nombre attendu")?,
            "--walkers" => o.walkers = value()?.parse().context("--walkers : entier attendu")?,
            "--cars" => o.cars = value()?.parse().context("--cars : entier attendu")?,
            "--planes" => o.planes = value()?.parse().context("--planes : entier attendu")?,
            "--trees" => o.trees = value()?.parse().context("--trees : entier attendu")?,
            "--shops" => o.shops = value()?.parse().context("--shops : entier attendu")?,
            "--hour" => o.hour = value()?.parse().context("--hour : nombre attendu")?,
            "--quality" => o.quality = value()?,
            "--seed" => o.seed = value()?.parse().context("--seed : entier attendu")?,
            "--bench" => o.bench = Some(value()?.parse().context("--bench : entier attendu")?),
            "--size" => {
                let text = value()?;
                let (w, h) = text
                    .split_once('x')
                    .context("--size : format LARGEURxHAUTEUR attendu (ex. 1280x720)")?;
                o.size = (w.parse()?, h.parse()?);
            }
            "--out" => o.out = value()?.into(),
            "--png" => o.png = Some(value()?.into()),
            "--offscreen" => o.offscreen = true,
            "--vsync" => o.vsync = true,
            other => bail!(
                "option « {other} » inconnue ; options : --city M, --walkers N, --cars N, \
                 --planes N, --trees N, --shops N, --hour H, --quality Q, --seed S, --bench N, \
                 --offscreen, --size LxH, --vsync, --out f.json, --png f.png"
            ),
        }
    }
    Ok(o)
}

/// Appels MCP, comme l'IA.
struct Ai {
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Ai {
    fn call(&mut self, engine: &mut Engine, tool: &str, args: Value) -> Result<String> {
        let (request, rx) = McpRequest::new("ville_rp", tool, args);
        let mut ctx = ToolContext {
            engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.assets,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        let reply = rx
            .blocking_recv()
            .with_context(|| format!("pas de réponse de {tool}"))?
            .map_err(|e| anyhow::anyhow!("{tool} : {e}"))?;
        Ok(reply
            .into_iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => Some(t),
                _ => None,
            })
            .unwrap_or_default())
    }
}

/// Copie les modèles du dépôt dans le dossier de la démo (le kit de la ville y est généré).
fn prepare_assets(options: &Options) -> Result<PathBuf> {
    let dir = std::env::temp_dir().join("simpleengine_ville_rp");
    for rel in COPIED_ASSETS {
        let from = options.repo_assets.join(rel);
        let to = dir.join(rel);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(&from, &to).with_context(|| {
            format!(
                "copie de {} impossible (dossier d'assets du dépôt : {})",
                from.display(),
                options.repo_assets.display()
            )
        })?;
    }
    Ok(dir)
}

/// Compteurs affichés et écrits dans le rapport.
#[derive(Default, Clone)]
struct Counts {
    city_entities: usize,
    buildings: usize,
    shops: usize,
    walkers: usize,
    cars: usize,
    planes: usize,
    trees: u64,
    lamps: usize,
}

impl Counts {
    fn objects(&self) -> u64 {
        (self.city_entities + self.shops + self.walkers + self.cars + self.planes) as u64
            + self.trees
    }
}

/// Construit toute la ville. Renvoie la caméra et les compteurs.
fn build(engine: &mut Engine, options: &Options) -> Result<(se_ecs::entity::Entity, Counts)> {
    let assets = prepare_assets(options)?;
    let mut ai = Ai {
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets: assets.clone(),
    };
    let begin = Instant::now();
    let params = CityParams {
        seed: options.seed,
        size: [options.city, options.city],
        floors: [2, 6],
        ..CityParams::default()
    };
    let text = ai.call(
        engine,
        "city_generate",
        json!({ "params": params, "confirm": true }),
    )?;
    println!("{text}");
    // Même plan que celui de l'outil (génération déterministe) : rues pour la circulation,
    // portes pour les magasins.
    let kit_path = assets
        .join(se_populate::DEFAULT_KIT_DIR)
        .join("ville_simple.sekit");
    let kit = match std::fs::read_to_string(&kit_path) {
        Ok(text) => Kit::from_json(&text, &kit_path.display().to_string())?,
        Err(_) => se_populate::default_kit(),
    };
    let city = City::generate(&params, &kit)?;
    let city_entities = engine
        .world
        .query::<&se_populate::CityPiece>()
        .iter(&engine.world)
        .count();
    let mut counts = Counts {
        city_entities,
        buildings: city.buildings.len(),
        ..Counts::default()
    };

    counts.shops = spawn_shops(engine, &city, &kit, options.shops);
    // Chaussées interdites aux piétons hors des passages : ils marchent sur les trottoirs et
    // traversent aux carrefours, où les voitures les laissent passer.
    let network = se_populate::TrafficNetwork::from_city(&city)?;
    for (center, half) in network.road_segments(3.0) {
        engine.world.spawn((
            se_nav::NavObstacle {
                shape: se_nav::ObstacleShape::Box {
                    half_extents: [half.x, half.y],
                },
                height: 0.0,
            },
            Transform3d::from_xyz(center.x, 0.0, center.y),
        ));
    }
    let text = ai.call(engine, "nav_build", json!({}))?;
    println!("navmesh : {}", first_line(&text));
    if options.walkers > 0 {
        let text = ai.call(
            engine,
            "crowd_spawn",
            // Mode « path » : A* par piéton (budget par tick). Les flow fields du mode « mixed »
            // coûtent ~60 ms chacun sur une ville d'1 km avec 100+ destinations.
            json!({
                "count": options.walkers,
                "seed": options.seed,
                "model": WALKER_MODEL,
                "mode": "path",
                "min": [city.bounds.min.x, city.bounds.min.y],
                "max": [city.bounds.max.x, city.bounds.max.y]
            }),
        )?;
        println!("{}", first_line(&text));
        // Les piétons marchent : clip « marche », vitesse de lecture proportionnelle.
        let mut q = engine.world.query::<(se_ecs::entity::Entity, &NavAgent)>();
        let walkers: Vec<(se_ecs::entity::Entity, f32)> =
            q.iter(&engine.world).map(|(e, a)| (e, a.speed)).collect();
        counts.walkers = walkers.len();
        for (k, (entity, speed)) in walkers.into_iter().enumerate() {
            engine.world.entity_mut(entity).insert(Animator {
                clip: "marche".to_owned(),
                time: (k as f32 * 0.37) % 1.0,
                speed: speed / 1.4,
                looping: true,
            });
        }
    }

    let traffic = TrafficSim::new(
        &city,
        TrafficParams {
            seed: options.seed,
            cars: options.cars,
            planes: options.planes,
            ..TrafficParams::default()
        },
    )?;
    install_traffic(engine)?;
    for index in 0..traffic.cars.len() as u32 {
        let pose = traffic
            .car_pose(index as usize)
            .unwrap_or(se_populate::Pose {
                position: Vec3::ZERO,
                yaw_degrees: 0.0,
                roll_degrees: 0.0,
            });
        engine.world.spawn((
            Name(format!("Voiture {index}")),
            Model3d {
                tint: CAR_COLORS[index as usize % CAR_COLORS.len()],
                ..Model3d::new(CAR_MODEL)
            },
            Transform3d {
                translation: pose.position,
                rotation: Vec3::new(0.0, pose.yaw_degrees, 0.0),
                ..Transform3d::IDENTITY
            },
            TrafficCar { index },
        ));
    }
    for index in 0..traffic.flights.len() as u32 {
        engine.world.spawn((
            Name(format!("Avion {index}")),
            Model3d::new(PLANE_MODEL),
            Transform3d {
                scale: Vec3::splat(2.5),
                ..Transform3d::IDENTITY
            },
            Aircraft { index },
        ));
    }
    counts.cars = traffic.cars.len();
    counts.planes = traffic.flights.len();
    engine.world.insert_resource(traffic);

    counts.trees = spawn_forest(&mut engine.world, &city, options.trees).1;
    let cam = engine
        .world
        .spawn((
            Name("Caméra de la démo".to_owned()),
            Camera3d {
                far: 6000.0,
                ..Camera3d::default()
            },
            Transform3d::from_xyz(0.0, 300.0, options.city),
        ))
        .id();
    se_command::assign_ids(&mut engine.world, &engine.registry);
    if options.night() {
        counts.lamps = light_up(&mut engine.world);
        se_command::assign_ids(&mut engine.world, &engine.registry);
    }

    ai.call(
        engine,
        "set_time_of_day",
        json!({ "hour": options.hour, "day_length": 0 }),
    )?;
    ai.call(
        engine,
        "set_render_quality",
        json!({ "quality": options.quality }),
    )?;
    println!(
        "ville prête en {:.1} s : {} objets ({} pièces de ville, {} bâtiments, {} magasins, \
         {} piétons, {} voitures, {} avions, {} arbres)",
        begin.elapsed().as_secs_f32(),
        counts.objects(),
        counts.city_entities,
        counts.buildings,
        counts.shops,
        counts.walkers,
        counts.cars,
        counts.planes,
        counts.trees
    );
    Ok((cam, counts))
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default()
}

/// Magasins : une boutique tenue à la porte (destination des piétons) et une enseigne
/// colorée, aux mêmes places que dans la ville en ligne (`se_living_city`).
fn spawn_shops(engine: &mut Engine, city: &City, kit: &Kit, wanted: u32) -> usize {
    let spots = LivingPlan::place_shops(city, kit, wanted);
    let made = spots.len();
    for spot in spots {
        let entries = spot
            .items
            .iter()
            .enumerate()
            .map(|(k, item)| ShopEntry {
                item: (*item).to_owned(),
                stock: 20 + (k as u32) * 5,
                price: 3 + (k as i64) * 4,
                target: 0,
            })
            .collect();
        engine.world.spawn((
            Name(spot.name.clone()),
            Shop {
                entries,
                coins: 200,
                buy_ratio: 0.6,
            },
            Landmark {
                kind: "shop".to_owned(),
            },
            Model3d {
                tint: spot.color,
                ..Model3d::new("@cube")
            },
            spot.sign(),
        ));
    }
    made
}

/// Lampe torche tenue par le passant de la vue « rue ».
#[derive(se_ecs::component::Component)]
struct Torch;

/// Flux d'un lampadaire de rue de 4 m.
const STREET_LUMENS: f32 = 4000.0;

/// Allume la ville : deux phares par voiture, un tube au-dessus de chaque enseigne, les
/// lampadaires et une lampe torche, tous avec leurs ombres. Renvoie le nombre de lampes.
fn light_up(world: &mut World) -> usize {
    let cars: Vec<EntityId> = world
        .query_filtered::<&EntityId, With<TrafficCar>>()
        .iter(world)
        .copied()
        .collect();
    let headlight = PointLight {
        kind: LampKind::Spot,
        color: [1.0, 0.93, 0.82],
        lumens: Some(HEADLIGHT_LUMENS),
        angle: 60.0,
        blend: 0.6,
        range: 45.0,
        ..PointLight::default()
    };
    for car in &cars {
        for side in [-0.62, 0.62] {
            let local = Transform3d {
                translation: Vec3::new(side, 0.05, -2.3),
                rotation: Vec3::new(-2.0, 0.0, 0.0),
                ..Transform3d::IDENTITY
            };
            world.spawn((
                Name("Phare".to_owned()),
                headlight.clone(),
                local,
                Parent {
                    id: *car,
                    local: Some(LocalTransform::D3(local)),
                },
            ));
        }
    }
    let signs: Vec<Transform3d> = world
        .query_filtered::<&Transform3d, With<Shop>>()
        .iter(world)
        .copied()
        .collect();
    for (k, sign) in signs.iter().enumerate() {
        world.spawn((
            Name("Néon".to_owned()),
            PointLight {
                kind: LampKind::Tube,
                color: NEON_COLORS[k % NEON_COLORS.len()],
                lumens: Some(2500.0),
                range: 14.0,
                size: Some([2.4, 0.04]),
                ..PointLight::default()
            },
            Transform3d {
                translation: sign.translation + Vec3::Y * 0.5,
                scale: Vec3::ONE,
                ..*sign
            },
        ));
    }
    world.spawn((
        Name("Lampe torche".to_owned()),
        Torch,
        PointLight {
            kind: LampKind::Spot,
            lumens: Some(800.0),
            angle: 32.0,
            blend: 0.5,
            range: 40.0,
            ..PointLight::default()
        },
        Transform3d::IDENTITY,
    ));
    // Les lampadaires de la ville : une dalle lumineuse sous chaque tête.
    let posts: Vec<Transform3d> = world
        .query::<(&Transform3d, &Model3d)>()
        .iter(world)
        .filter(|(_, model)| model.model.contains("lampadaire"))
        .map(|(at, _)| *at)
        .collect();
    for post in &posts {
        world.spawn((
            Name("Lampadaire".to_owned()),
            PointLight {
                kind: LampKind::Panel,
                color: [1.0, 0.78, 0.5],
                lumens: Some(STREET_LUMENS),
                range: 16.0,
                size: Some([0.36, 0.36]),
                visible: true,
                ..PointLight::default()
            },
            Transform3d {
                translation: post.translation + Vec3::Y * 3.94,
                rotation: Vec3::new(-90.0, 0.0, 0.0),
                scale: Vec3::ONE,
                ..Transform3d::IDENTITY
            },
        ));
    }
    let off = std::env::var("SANS_OMBRE").unwrap_or_default();
    let mut lamps = world.query::<(&Name, &mut PointLight)>();
    for (name, mut lamp) in lamps.iter_mut(world) {
        if !off.is_empty() && name.0.contains(&off) {
            lamp.shadows = false;
        }
    }
    println!("lampadaires allumés : {}", posts.len());
    cars.len() * 2 + signs.len() + posts.len() + 1
}

/// Caméras de la démo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum View {
    Aerial,
    Chase,
    Street,
    Plane,
}

impl View {
    const ALL: [Self; 4] = [Self::Aerial, Self::Chase, Self::Street, Self::Plane];

    fn name(self) -> &'static str {
        match self {
            Self::Aerial => "survol",
            Self::Chase => "voiture",
            Self::Street => "rue",
            Self::Plane => "avion",
        }
    }

    /// Vue du banc à une image donnée : survol puis poursuite ; la nuit, au ras des lampes.
    fn of_bench(frame: u32, frames: u32, night: bool) -> Self {
        match (frame < WARMUP + frames / 2, night) {
            (true, false) => Self::Aerial,
            (false, true) => Self::Street,
            _ => Self::Chase,
        }
    }

    fn next(self) -> Self {
        let i = Self::ALL.iter().position(|v| *v == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
}

/// Œil et cible de la caméra pour une vue à l'instant `t`.
fn camera_for(engine: &Engine, view: View, t: f32, city: f32) -> (Vec3, Vec3) {
    let sim = engine.world.get_resource::<TrafficSim>();
    match view {
        View::Aerial => {
            let a = t * 0.04;
            let r = city * 0.75;
            (
                Vec3::new(a.cos() * r, city * 0.28, a.sin() * r),
                Vec3::new(0.0, 0.0, 0.0),
            )
        }
        View::Chase => match sim.and_then(|s| s.car_pose(0)) {
            Some(p) => {
                let yaw = p.yaw_degrees.to_radians();
                let fwd = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
                (
                    p.position - fwd * 9.0 + Vec3::Y * 3.5,
                    p.position + fwd * 12.0 + Vec3::Y * 1.0,
                )
            }
            None => (Vec3::new(0.0, 50.0, 80.0), Vec3::ZERO),
        },
        View::Street => {
            // Sur le trottoir d'une rue nord-sud près du centre, regard le long de la rue.
            let near = |streets: &[se_populate::Street]| {
                streets
                    .iter()
                    .min_by(|a, b| a.center.abs().total_cmp(&b.center.abs()))
                    .map(|s| (s.center, s.half_width))
            };
            match sim
                .and_then(|s| Some((near(&s.network.north_south)?, near(&s.network.east_west)?)))
            {
                Some(((x, hw), (z, _))) => {
                    let back = 45.0 + (t * 0.3).sin() * 8.0;
                    (
                        Vec3::new(x + hw + 1.5, 1.7, z + back),
                        Vec3::new(x - 1.0, 4.0, z - 80.0),
                    )
                }
                None => (Vec3::new(0.0, 2.0, 25.0), Vec3::new(0.0, 2.0, 0.0)),
            }
        }
        View::Plane => match sim.and_then(|s| s.flight_pose(0)) {
            Some(p) => {
                let yaw = p.yaw_degrees.to_radians();
                let fwd = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
                (
                    p.position - fwd * 40.0 + Vec3::Y * 10.0,
                    p.position + fwd * 60.0 - Vec3::Y * 25.0,
                )
            }
            None => (Vec3::new(0.0, 300.0, 300.0), Vec3::ZERO),
        },
    }
}

thread_local! {
    static VUE: std::cell::Cell<Option<(Vec3, Vec3)>> = const { std::cell::Cell::new(None) };
}

/// Place la caméra de la démo selon la vue et le temps.
fn place_camera(engine: &mut Engine, cam: se_ecs::entity::Entity, view: View, t: f32, city: f32) {
    let (eye, target) = camera_for(engine, view, t, city);
    let (eye, target) = match std::env::var("ENSEIGNE").ok().and_then(|v| v.parse::<usize>().ok()) {
        Some(k) => {
            let mut signs: Vec<Transform3d> = engine.world.query_filtered::<&Transform3d, With<Shop>>().iter(&engine.world).copied().collect();
            signs.sort_by(|a, b| a.translation.length().total_cmp(&b.translation.length()));
            let s = signs[k % signs.len()];
            let yaw = s.rotation.y.to_radians();
            let front = Vec3::new(yaw.sin(), 0.0, yaw.cos()) * std::env::var("SENS").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0f32);
            let side = front.cross(Vec3::Y);
            (s.translation + front * 7.0 + side * 3.0 + Vec3::Y * 0.2, s.translation - Vec3::Y * 0.8)
        }
        None => (eye, target),
    };
    if std::env::var_os("ENSEIGNE").is_some() {
        VUE.with(|v| v.set(Some((eye, target))));
    }
    if let Ok(mut e) = engine.world.get_entity_mut(cam) {
        if let Some(mut tr) = e.get_mut::<Transform3d>() {
            tr.translation = eye;
        }
        if let Some(mut c) = e.get_mut::<Camera3d>() {
            c.target = Some(target);
        }
    }
    // Lampe tenue à la main, un peu à droite et plus bas que les yeux.
    let forward = (target - eye).normalize_or_zero();
    let right = forward.cross(Vec3::Y).normalize_or_zero();
    let mut torches = engine
        .world
        .query_filtered::<&mut Transform3d, With<Torch>>();
    for mut torch in torches.iter_mut(&mut engine.world) {
        torch.translation = eye + forward * 0.4 + right * std::env::var("ECART").ok().and_then(|v| v.parse().ok()).unwrap_or(0.3f32) - Vec3::Y * 0.35;
        torch.rotation = Vec3::new(
            forward.y.clamp(-1.0, 1.0).asin().to_degrees() - 4.0,
            (-forward.x).atan2(-forward.z).to_degrees(),
            0.0,
        );
    }
}

#[derive(Default)]
struct Bench {
    frames: u32,
    cpu: Duration,
    total: Duration,
    worst: Duration,
    tick: Duration,
    /// Par vue : images, puis temps cumulé (ms) de chaque étape du processeur.
    stages: BTreeMap<&'static str, (u32, BTreeMap<String, f64>)>,
}

impl Bench {
    fn add(&mut self, cpu: Duration, total: Duration) {
        self.frames += 1;
        self.cpu += cpu;
        self.total += total;
        self.worst = self.worst.max(total);
    }

    /// Range les étapes de l'image : le rendu donne les siennes, le reste de `cpu` est la
    /// lecture du monde et l'attente de la fenêtre.
    fn add_stages(&mut self, engine: &Engine, view: View, cpu: Duration) {
        let Some(info) = engine.world.get_resource::<RenderInfo>() else {
            return;
        };
        let (images, stages) = self.stages.entry(view.name()).or_default();
        *images += 1;
        let mut rest = cpu.as_secs_f64() * 1000.0;
        for stage in info.profile["cpu_stages"].as_array().into_iter().flatten() {
            let (Some(name), Some(ms)) = (stage["name"].as_str(), stage["ms"].as_f64()) else {
                continue;
            };
            rest -= ms;
            *stages.entry(name.to_owned()).or_default() += ms;
        }
        *stages.entry("hors du rendu".to_owned()).or_default() += rest;
    }

    /// Temps moyen (ms) de chaque étape, par vue.
    fn stages_ms(&self) -> serde_json::Value {
        let mean = |(images, stages): &(u32, BTreeMap<String, f64>)| {
            let ms = |sum: &f64| sum / f64::from((*images).max(1));
            json!(
                stages
                    .iter()
                    .map(|(name, sum)| (name.clone(), ms(sum)))
                    .collect::<BTreeMap<_, _>>()
            )
        };
        self.stages
            .iter()
            .map(|(view, of_view)| ((*view).to_owned(), mean(of_view)))
            .collect::<serde_json::Map<_, _>>()
            .into()
    }

    fn ms(d: Duration, n: u32) -> f64 {
        d.as_secs_f64() * 1000.0 / f64::from(n.max(1))
    }

    fn write(&self, o: &Options, adapter: &str, counts: &Counts, engine: &Engine) -> Result<()> {
        let total_ms = Self::ms(self.total, self.frames);
        let crowd = engine.world.get_resource::<CrowdStats>().cloned();
        let traffic = engine.world.get_resource::<TrafficSim>().map(|s| s.stats);
        let report = json!({
            "version": 1,
            "adapter": adapter,
            "mode": if o.offscreen { "offscreen" } else { "window" },
            "size": [o.size.0, o.size.1],
            "quality": o.quality,
            "objects": counts.objects(),
            "city_entities": counts.city_entities,
            "buildings": counts.buildings,
            "shops": counts.shops,
            "walkers": counts.walkers,
            "cars": counts.cars,
            "planes": counts.planes,
            "trees": counts.trees,
            "frames": self.frames,
            "cpu_ms_avg": Self::ms(self.cpu, self.frames),
            "cpu_stages_ms": self.stages_ms(),
            "frame_ms_avg": total_ms,
            "frame_ms_worst": self.worst.as_secs_f64() * 1000.0,
            "fps_avg": 1000.0 / total_ms.max(1e-6),
            "logic_ms_per_frame": Self::ms(self.tick, self.frames),
            "lamps": counts.lamps,
            "gpu": engine
                .world
                .get_resource::<RenderInfo>()
                .map(|i| i.profile.clone()),
            // Objets vus par les rayons et nombre de reconstructions de leurs structures.
            "ray_tracing": engine
                .world
                .get_resource::<RenderInfo>()
                .map(|i| i.ray_tracing.clone()),
            "crowd": crowd,
            "traffic": traffic,
        });
        let text = serde_json::to_string_pretty(&report)?;
        std::fs::write(&o.out, &text)
            .with_context(|| format!("écriture de {} impossible", o.out.display()))?;
        println!("{text}");
        println!(
            "\nRésultat : {:.0} FPS ({:.2} ms par image, pire {:.1} ms), {} objets — écrit dans {}",
            1000.0 / total_ms.max(1e-6),
            total_ms,
            self.worst.as_secs_f64() * 1000.0,
            counts.objects(),
            o.out.display()
        );
        Ok(())
    }
}

fn run_offscreen(
    mut engine: Engine,
    cam: se_ecs::entity::Entity,
    counts: &Counts,
    o: &Options,
) -> Result<()> {
    let mut renderer = OffscreenRenderer::new(o.size.0, o.size.1).context("pas de GPU")?;
    let adapter = renderer.gpu().adapter_summary();
    println!("GPU : {adapter}");
    let mut models = SceneModels::new(asset_dir());
    let frames = o.bench.unwrap_or(60);
    let mut bench = Bench::default();
    let step = engine.step();
    for i in 0..WARMUP + frames {
        let t = i as f32 * step.as_secs_f32();
        let view = View::of_bench(i, frames, o.night());
        let logic = Instant::now();
        engine.advance(step);
        let logic = logic.elapsed();
        place_camera(&mut engine, cam, view, t, o.city);
        let begin = Instant::now();
        view3d::draw_offscreen(&mut renderer, o.size, &mut engine, &mut models)?;
        let cpu = begin.elapsed();
        renderer.gpu().wait_idle()?;
        if i >= WARMUP {
            bench.add(cpu, begin.elapsed());
            bench.tick += logic;
            bench.add_stages(&engine, view, cpu);
        }
    }
    if let Some(png) = &o.png {
        // Une image par vue : ville.png → ville_survol.png, ville_voiture.png…
        for view in View::ALL {
            place_camera(&mut engine, cam, view, 4.0, o.city);
            let (eye, target) = camera_for(&engine, view, 4.0, o.city);
            let (eye, target) = VUE.with(|v| v.get()).unwrap_or((eye, target));
            let image = view3d::render_offscreen(
                &mut renderer,
                o.size,
                &mut engine,
                &mut models,
                (Some(eye), Some(target)),
            )?;
            let stem = png.file_stem().and_then(|s| s.to_str()).unwrap_or("ville");
            let path = png.with_file_name(format!("{stem}_{}.png", view.name()));
            std::fs::write(&path, image.to_png()?)?;
            println!("image : {}", path.display());
        }
    }
    bench.write(o, &adapter, counts, &engine)
}

fn asset_dir() -> PathBuf {
    std::env::temp_dir().join("simpleengine_ville_rp")
}

struct App {
    options: Options,
    engine: Engine,
    cam: se_ecs::entity::Entity,
    counts: Counts,
    models: SceneModels,
    view: View,
    started: Instant,
    window: Option<Arc<Window>>,
    renderer: Option<WindowRenderer>,
    last_frame: Instant,
    second: (Instant, u32),
    frame_index: u32,
    bench: Bench,
    adapter: String,
    error: Option<anyhow::Error>,
}

impl App {
    fn init(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let attributes = Window::default_attributes()
            .with_title("SimpleEngine — ville RP")
            .with_inner_size(PhysicalSize::new(self.options.size.0, self.options.size.1));
        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .context("création de la fenêtre impossible")?,
        );
        let mut renderer = WindowRenderer::new(window.clone())?;
        renderer.set_vsync(self.options.vsync && self.options.bench.is_none());
        self.adapter = renderer.gpu().adapter_summary();
        println!("GPU : {}", self.adapter);
        self.window = Some(window);
        self.renderer = Some(renderer);
        self.last_frame = Instant::now();
        Ok(())
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let now = Instant::now();
        let elapsed = (now - self.last_frame).min(Duration::from_millis(250));
        let logic = Instant::now();
        self.engine.advance(elapsed);
        let logic = logic.elapsed();
        self.last_frame = now;
        let t = self.started.elapsed().as_secs_f32();
        if let Some(frames) = self.options.bench {
            self.view = View::of_bench(self.frame_index, frames, self.options.night());
        }
        place_camera(&mut self.engine, self.cam, self.view, t, self.options.city);
        let Some(renderer) = &mut self.renderer else {
            return Ok(());
        };
        let alpha = self.engine.alpha();
        let begin = Instant::now();
        view3d::render_window(
            renderer,
            &mut self.engine.world,
            &self.engine.registry,
            alpha,
            &mut self.models,
            elapsed.as_secs_f32(),
        )?;
        let cpu = begin.elapsed();
        self.frame_index += 1;
        if let Some(frames) = self.options.bench {
            renderer.gpu().wait_idle()?;
            if self.frame_index > WARMUP {
                self.bench.add(cpu, begin.elapsed());
                self.bench.tick += logic;
                self.bench.add_stages(&self.engine, self.view, cpu);
            }
            if self.bench.frames >= frames {
                self.bench
                    .write(&self.options, &self.adapter, &self.counts, &self.engine)?;
                event_loop.exit();
            }
        }
        self.second.1 += 1;
        let since = self.second.0.elapsed();
        if since >= Duration::from_secs(1) {
            let fps = f64::from(self.second.1) / since.as_secs_f64();
            let stats = self
                .engine
                .world
                .get_resource::<TrafficSim>()
                .map(|s| s.stats)
                .unwrap_or_default();
            let line = format!(
                "{fps:.0} FPS · vue {} · {} objets · {} piétons · {} voitures ({} à l'arrêt) · {} avions",
                self.view.name(),
                self.counts.objects(),
                self.counts.walkers,
                stats.cars,
                stats.stopped,
                stats.planes
            );
            println!("{line}");
            if let Some(window) = &self.window {
                window.set_title(&format!("SimpleEngine — ville RP — {line}"));
            }
            self.second = (Instant::now(), 0);
        }
        Ok(())
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none()
            && let Err(err) = self.init(event_loop)
        {
            self.error = Some(err);
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested
            | WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(KeyCode::Escape),
                        state: ElementState::Pressed,
                        ..
                    },
                ..
            } => event_loop.exit(),
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(KeyCode::KeyC | KeyCode::Space),
                        state: ElementState::Pressed,
                        repeat: false,
                        ..
                    },
                ..
            } => self.view = self.view.next(),
            WindowEvent::Resized(size) => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.resize(size.width, size.height);
                }
            }
            WindowEvent::RedrawRequested => {
                if let Err(err) = self.redraw(event_loop) {
                    self.error = Some(err);
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}

fn main() -> Result<()> {
    let options = parse_options()?;
    let mut engine = Engine::new(20.0)?;
    let (cam, counts) = build(&mut engine, &options)?;
    if options.offscreen {
        return run_offscreen(engine, cam, &counts, &options);
    }
    let event_loop = EventLoop::new().context("création de la boucle d'événements impossible")?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let now = Instant::now();
    let mut app = App {
        models: SceneModels::new(asset_dir()),
        options,
        engine,
        cam,
        counts,
        view: View::Aerial,
        started: now,
        window: None,
        renderer: None,
        last_frame: now,
        second: (now, 0),
        frame_index: 0,
        bench: Bench::default(),
        adapter: String::new(),
        error: None,
    };
    event_loop.run_app(&mut app)?;
    if let Some(err) = app.error.take() {
        return Err(err);
    }
    Ok(())
}
