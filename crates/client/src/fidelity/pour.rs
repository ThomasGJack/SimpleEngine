//! Liquides versés côte à côte, calculés pendant que l'image se dessine : coût d'une image et
//! du calcul au rythme d'une partie.
//!
//! Sert à l'exemple `banc_ecoulement` et au tableau de fidélité, avec les mêmes calculs.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use glam::Quat;
use glam::Vec3;
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::query::With;
use se_ecs::{Camera3d, RenderInfo, Transform3d};
use se_liquid::{LiquidDetail, LiquidDrops};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::OffscreenRenderer;
use serde_json::{Value, json};

use crate::view3d::{self, SceneModels};

/// Images par seconde visées.
pub const RATE: f64 = 60.0;
/// Images avant la mesure : shaders et éclairage indirect prêts.
const WARMUP: u32 = 90;
/// Hauteur des becs au-dessus du fond (m), et leur rayon.
const FALL: f32 = 0.09;
const RADIUS: f32 = 0.005;
/// Côté d'un bac, hauteur de ses parois, écart entre deux (m).
const SIDE: f32 = 0.08;
const WALL: f32 = 0.014;
const APART: f32 = 0.094;

/// Bacs d'un essai de liquides posés, par rangées de cinq.
const SETTLED: usize = 20;
/// Temps de jeu laissé aux liquides versés pour s'endormir (s).
const REST: u32 = 40;

/// Ce que l'essai montre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PourScene {
    /// Un bec et un bac par liquide.
    #[default]
    Taps,
    /// Un ruisseau qui tombe d'une marche.
    Cascade,
    /// Vingt fonds de liquide versés, puis endormis avant la mesure.
    Settled,
}

/// Réglages d'un essai.
#[derive(Debug, Clone)]
pub struct PourTrial {
    /// Liquides, un bac chacun.
    pub liquids: Vec<String>,
    /// Durée (s).
    pub seconds: f64,
    /// Débit de chaque bec (ml/s).
    pub rate: f32,
    /// Préréglage du rendu.
    pub quality: String,
    /// Taille de l'image.
    pub size: (u32, u32),
    /// Cellules de liquide au plus ; sans lui, la qualité décide.
    pub cells: Option<usize>,
    /// Dossier où enregistrer chaque image, sans rien mesurer ni tenir le rythme.
    pub png: Option<PathBuf>,
    pub scene: PourScene,
    /// Le même décor sans aucun liquide : la différence est le prix des liquides.
    pub dry: bool,
    /// Calcul complet : tout au plus fin, sans gros grains au cœur. Pour comparer.
    pub exact: bool,
    /// Recalcule les liquides arrêtés à chaque image. Pour comparer.
    pub afresh: bool,
    /// La caméra tourne autour du décor (degrés par seconde).
    pub turn: f32,
}

impl Default for PourTrial {
    fn default() -> Self {
        Self {
            liquids: vec!["honey".to_owned(), "water".to_owned()],
            seconds: 6.0,
            rate: 15.0,
            quality: "ultra".to_owned(),
            size: (1280, 720),
            cells: None,
            png: None,
            scene: PourScene::Taps,
            dry: false,
            exact: false,
            afresh: false,
            turn: 0.0,
        }
    }
}

fn call(engine: &mut Engine, tool: &str, args: Value) -> Result<Value> {
    let (request, rx) = McpRequest::new("banc_ecoulement", tool, args);
    let mut ctx = ToolContext {
        engine,
        history: &mut CommandHistory::default(),
        run: &mut RunState::default(),
        log: &mut McpLog::default(),
        assets_root: &std::env::temp_dir(),
        screenshot: None,
        asset_server: None,
    };
    handle_request(&mut ctx, request);
    let content = rx
        .blocking_recv()
        .context("pas de réponse")?
        .map_err(|e| anyhow::anyhow!("{tool} : {e}"))?;
    Ok(match content.into_iter().next() {
        Some(ToolContent::Json(v)) => v,
        Some(ToolContent::Text(t)) => serde_json::from_str(&t).unwrap_or(Value::String(t)),
        _ => Value::Null,
    })
}

fn create(engine: &mut Engine, components: Value) -> Result<Value> {
    let made = call(engine, "create_entity", json!({ "components": components }))?;
    Ok(made["id"].clone())
}

/// Bloc fixe, en matériau de la bibliothèque ou en verre.
fn block(engine: &mut Engine, at: [f32; 3], size: [f32; 3], matter: Option<&str>) -> Result<()> {
    let mut parts = json!({
        "Transform3d": { "translation": at, "scale": size },
        "Model3d": { "model": "@cube" },
        "RigidBody3d": { "kind": "fixed" },
        "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } }
    });
    if matter.is_none() {
        parts["Material3d"] = json!({ "shading": "glass", "base_color": [0.8, 0.9, 0.95, 1.0],
                                      "opacity": 0.03, "roughness": 0.02 });
    }
    let id = create(engine, parts)?;
    if let Some(matter) = matter {
        call(
            engine,
            "matter_apply",
            json!({ "id": id, "material": matter }),
        )?;
    }
    Ok(())
}

/// Un ruisseau, une marche, et la suite du ruisseau en bas.
fn cascade(engine: &mut Engine, o: &PourTrial) -> Result<()> {
    create(
        engine,
        json!({ "Environment": { "time_of_day": 10.5, "season": "summer" } }),
    )?;
    let stone = Some("ardoise");
    block(engine, [0.0, -0.51, 0.0], [20.0, 1.0, 20.0], Some("terre"))?;
    block(engine, [-0.75, 0.25, 0.0], [1.5, 0.5, 0.5], stone)?;
    block(engine, [0.75, 0.0, 0.0], [1.5, 0.02, 0.5], stone)?;
    for side in [-1.0, 1.0] {
        block(
            engine,
            [-0.75, 0.33, side * 0.275],
            [1.5, 0.66, 0.05],
            stone,
        )?;
        block(engine, [0.75, 0.04, side * 0.275], [1.5, 0.12, 0.05], stone)?;
    }
    block(engine, [-1.525, 0.33, 0.0], [0.05, 0.66, 0.6], stone)?;
    if !o.dry {
        create(
            engine,
            json!({ "Transform3d": { "translation": [0.0, 0.0, 0.0] },
                    "LiquidFlow": { "size": [3.0, 0.5], "cell": 0.05,
                                    "edges": ["wall", "open", "wall", "wall"] } }),
        )?;
        create(
            engine,
            json!({ "Transform3d": { "translation": [-0.6, 0.55, 0.0] },
                    "LiquidSource": { "rate": 0.008, "radius": 0.15 } }),
        )?;
    }
    create(
        engine,
        json!({ "Camera3d": {},
                "Transform3d": { "translation": [1.2, 1.15, -1.05],
                                 "rotation": [-32.0, 128.0, 0.0] } }),
    )?;
    call(
        engine,
        "set_render_quality",
        json!({ "quality": o.quality }),
    )?;
    Ok(())
}

/// Quatre parois de verre autour de `floor`.
fn tray(engine: &mut Engine, [x, floor, z]: [f32; 3]) -> Result<()> {
    let y = floor + WALL / 2.0;
    for s in [-1.0, 1.0] {
        block(
            engine,
            [x + s * SIDE / 2.0, y, z],
            [0.002, WALL, SIDE],
            None,
        )?;
        block(
            engine,
            [x, y, z + s * SIDE / 2.0],
            [SIDE, WALL, 0.002],
            None,
        )?;
    }
    Ok(())
}

/// Vingt bacs, 4 ml dans chacun.
fn settled(engine: &mut Engine, o: &PourTrial) -> Result<()> {
    create(
        engine,
        json!({ "Environment": { "time_of_day": 10.5, "season": "summer" } }),
    )?;
    block(
        engine,
        [0.0, -0.495, 0.0],
        [20.0, 1.0, 20.0],
        Some("ardoise"),
    )?;
    for i in 0..SETTLED {
        let (column, row) = (i % 5, i / 5);
        let at = [
            (column as f32 - 2.0) * APART,
            0.005,
            (row as f32 - 1.5) * APART,
        ];
        tray(engine, at)?;
        if !o.dry {
            let liquid = &o.liquids[i % o.liquids.len().max(1)];
            // Un versement par bac : `liquid_pour` réunirait ceux du même liquide.
            let mut drops = LiquidDrops::new(liquid);
            drops.spill(Vec3::new(at[0], 0.03, at[2]), 4e-6, Vec3::ZERO);
            let place = Transform3d {
                translation: Vec3::from(at),
                ..Transform3d::default()
            };
            engine.world.spawn((place, drops));
        }
    }
    create(
        engine,
        json!({ "Camera3d": {},
                "Transform3d": { "translation": [0.0, 0.32, -0.42],
                                 "rotation": [-38.0, 180.0, 0.0] } }),
    )?;
    call(
        engine,
        "set_render_quality",
        json!({ "quality": o.quality }),
    )?;
    Ok(())
}

/// Laisse les liquides versés s'endormir ; rend combien dorment, sur combien.
fn fall_asleep(engine: &mut Engine, cells: usize) -> (usize, usize) {
    let mut count = (0, 0);
    for _ in 0..REST * RATE as u32 {
        let live = false;
        (engine.world).insert_resource(LiquidDetail::Full { cells, live });
        engine.tick();
        let mut query = engine.world.query::<&LiquidDrops>();
        count = query
            .iter(&engine.world)
            .fold((0, 0), |(a, n), d| (a + usize::from(d.is_asleep()), n + 1));
        if count.0 == count.1 {
            break;
        }
    }
    count
}

/// Un bac et un bec par liquide, sur une planche d'ardoise.
fn stage(engine: &mut Engine, o: &PourTrial) -> Result<()> {
    create(
        engine,
        json!({ "Environment": { "time_of_day": 10.5, "season": "summer" } }),
    )?;
    block(engine, [0.0, -0.51, 0.0], [20.0, 1.0, 20.0], Some("noyer"))?;
    let wide = o.liquids.len() as f32 * APART;
    block(
        engine,
        [0.0, 0.0, 0.0],
        [wide + 0.03, 0.01, 0.13],
        Some("ardoise"),
    )?;
    create(
        engine,
        json!({ "Transform3d": { "translation": [0.0, 0.5, 0.7], "scale": [6.0, 1.2, 0.05] },
                "Model3d": { "model": "@cube" },
                "Material3d": { "base_color": [0.05, 0.075, 0.1, 1.0], "roughness": 0.9 } }),
    )?;
    let floor = 0.005;
    let speed = o.rate * 1e-6 / (std::f32::consts::PI * RADIUS * RADIUS);
    for (i, liquid) in o.liquids.iter().enumerate() {
        // La caméra regarde vers +Z : le premier liquide est à gauche.
        let x = wide / 2.0 - (i as f32 + 0.5) * APART;
        tray(engine, [x, floor, 0.0])?;
        let y = floor + FALL;
        let spout = create(
            engine,
            json!({ "Transform3d": { "translation": [x, y + 0.02, 0.0],
                                     "scale": [2.6 * RADIUS, 0.04, 2.6 * RADIUS] },
                    "Model3d": { "model": "@cylinder" } }),
        )?;
        call(
            engine,
            "matter_apply",
            json!({ "id": spout, "material": "acier" }),
        )?;
        if !o.dry {
            create(
                engine,
                json!({ "Transform3d": { "translation": [x, y, 0.0] },
                        "LiquidSource": { "rate": o.rate * 1e-6, "radius": RADIUS,
                                          "jet": [0.0, -speed, 0.0], "liquid": liquid } }),
            )?;
        }
    }
    let away = 0.115 + 0.75 * wide / 2.0;
    create(
        engine,
        json!({ "Camera3d": {},
                "Transform3d": { "translation": [0.0, 0.045 + 0.55 * away, -away],
                                 "rotation": [-27.0, 180.0, 0.0] } }),
    )?;
    call(
        engine,
        "set_render_quality",
        json!({ "quality": o.quality }),
    )?;
    Ok(())
}

/// Moyenne et pire valeur (ms).
#[derive(Debug, Clone, Copy, Default)]
pub struct Times {
    sum: f64,
    worst: f64,
    count: u32,
}

impl Times {
    fn add(&mut self, ms: f64) {
        self.sum += ms;
        self.worst = self.worst.max(ms);
        self.count += 1;
    }

    /// Moyenne (ms).
    #[must_use]
    pub fn mean(&self) -> f64 {
        self.sum / f64::from(self.count.max(1))
    }
}

impl std::fmt::Display for Times {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:.2} ms (pire {:.2})", self.mean(), self.worst)
    }
}

/// Mesures d'une seconde de partie.
#[derive(Debug, Clone, Default)]
pub struct Second {
    /// Image complète : logique et rendu.
    pub image: Times,
    /// Logique seule.
    pub tick: Times,
    /// Carte graphique.
    pub gpu: Times,
    /// Calcul du liquide, dans son fil.
    pub flow: Times,
    /// Temps de jeu que l'eau n'a pas suivi pendant cette seconde (s) : elle a coulé au ralenti.
    pub slowed: f64,
    /// Cellules de liquide à la fin de la seconde.
    pub cells: usize,
    /// Tours de dessin par image : autant de copies de l'image, entière ou en partie.
    pub turns: f64,
    /// Images en retard depuis le début, et pendant cette seconde.
    pub late: u32,
    pub late_now: u32,
    /// Durée moyenne (ms) de chaque étape du dessin, carte graphique puis processeur.
    pub stages: BTreeMap<String, f64>,
}

/// Verse les liquides et rend les mesures de chaque seconde. `say` reçoit le récit de l'essai.
///
/// # Errors
/// Liquide ou qualité inconnus, erreur GPU, image impossible à écrire.
pub fn run(
    renderer: &mut OffscreenRenderer,
    o: &PourTrial,
    mut say: impl FnMut(&str),
) -> Result<Vec<Second>> {
    let mut engine = Engine::new(RATE)?;
    se_physics::register_physics_components(&mut engine.registry)?;
    se_physics::register_physics3d_components(&mut engine.registry)?;
    se_liquid::install_liquids(&mut engine);
    engine.world.insert_resource(LiquidDetail::default());
    se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
    let mut models = SceneModels::new(std::env::temp_dir());
    match o.scene {
        PourScene::Taps => stage(&mut engine, o)?,
        PourScene::Cascade => cascade(&mut engine, o)?,
        PourScene::Settled => settled(&mut engine, o)?,
    }
    if o.exact {
        se_detail::install_detail(&mut engine);
        engine.world.spawn(se_detail::DetailSettings {
            everything: true,
            ..Default::default()
        });
    }
    for _ in 0..WARMUP {
        view3d::draw_offscreen(renderer, o.size, &mut engine, &mut models)?;
    }
    // Les images d'avance encore en file compteraient dans la première mesurée.
    renderer.gpu().wait_idle()?;
    let begin = Instant::now();
    renderer.renderer_3d()?.finish_pipelines();
    renderer.renderer_3d()?.keep_still_liquids(!o.afresh);
    say(&format!(
        "shaders encore en préparation après {WARMUP} images : {:.0} ms",
        begin.elapsed().as_secs_f64() * 1e3
    ));
    if o.scene == PourScene::Settled && !o.dry {
        let chosen = engine.world.get_resource::<LiquidDetail>().copied();
        let cells = match chosen {
            Some(LiquidDetail::Full { cells, .. }) => cells,
            _ => 0,
        };
        let (asleep, all) = fall_asleep(&mut engine, o.cells.unwrap_or(cells));
        say(&format!("{asleep} liquides endormis sur {all}"));
    }
    if let Some(dir) = &o.png {
        std::fs::create_dir_all(dir)?;
    }
    let frame = Duration::from_secs_f64(1.0 / RATE);
    let mut due = Instant::now() + frame;
    let mut late = 0;
    let mut slowed = 0.0;
    let mut out = Vec::new();
    for second in 1..=(o.seconds.ceil() as u32) {
        let mut now = Second::default();
        for n in 0..RATE as u32 {
            // Filmé image par image, le calcul prend son temps : rien ne doit l'alléger.
            let chosen = engine.world.get_resource::<LiquidDetail>().copied();
            let chosen = o.cells.or(match chosen {
                Some(LiquidDetail::Full { cells, .. }) => Some(cells),
                _ => None,
            });
            if let Some(cells) = chosen {
                let live = o.png.is_none();
                (engine.world).insert_resource(LiquidDetail::Full { cells, live });
            }
            if o.turn != 0.0 {
                let mut eyes = (engine.world).query_filtered::<&mut Transform3d, With<Camera3d>>();
                for mut eye in eyes.iter_mut(&mut engine.world) {
                    let step = o.turn / RATE as f32;
                    eye.translation = Quat::from_rotation_y(step.to_radians()) * eye.translation;
                    eye.rotation.y += step;
                }
            }
            let begin = Instant::now();
            engine.tick();
            now.tick.add(begin.elapsed().as_secs_f64() * 1e3);
            if let Some(dir) = &o.png {
                let image = view3d::with_offscreen_frame(
                    renderer,
                    o.size,
                    &mut engine,
                    &mut models,
                    |r, f| r.render_3d(f),
                )?;
                let path = dir.join(format!("{:04}.png", (second - 1) * RATE as u32 + n));
                std::fs::write(&path, image.to_png()?)?;
            } else {
                view3d::draw_offscreen(renderer, o.size, &mut engine, &mut models)?;
                renderer.gpu().wait_idle()?;
            }
            now.image.add(begin.elapsed().as_secs_f64() * 1e3);
            let profile = renderer.renderer_3d()?.profile();
            for (place, passes) in [
                ("carte", &profile.passes),
                ("processeur", &profile.cpu_stages),
            ] {
                for pass in passes {
                    if pass.name == "liquides (copie de l'image)" {
                        now.turns += 1.0 / RATE;
                    }
                    let name = format!("{place} : {}", pass.name);
                    *now.stages.entry(name).or_default() += f64::from(pass.ms) / RATE;
                }
            }
            let made = profile.pipelines_created;
            if made > 0 {
                say(&format!(
                    "seconde {second}, image {n} : {made} shaders créés pendant l'image"
                ));
            }
            now.gpu.add(
                engine
                    .world
                    .get_resource::<RenderInfo>()
                    .and_then(|i| i.profile["gpu_ms"].as_f64())
                    .unwrap_or(0.0),
            );
            // Tous les versements avancent en même temps : le plus long compte.
            let mut query = engine.world.query::<&LiquidDrops>();
            let costs: Vec<(f32, usize)> = (query.iter(&engine.world))
                .filter_map(LiquidDrops::flowing_cost)
                .collect();
            now.flow
                .add(f64::from(costs.iter().fold(0.0_f32, |m, c| m.max(c.0))) * 1e3);
            let behind = (query.iter(&engine.world))
                .map(|d| f64::from(d.slowed()))
                .fold(0.0, f64::max);
            now.slowed += (behind - slowed).max(0.0);
            slowed = behind;
            now.cells = costs.iter().map(|c| c.1).sum();
            if o.png.is_none() {
                let clock = Instant::now();
                if clock > due {
                    late += 1;
                    now.late_now += 1;
                    due = clock;
                } else {
                    std::thread::sleep(due - clock);
                }
                due += frame;
            }
        }
        now.late = late;
        say(&format!(
            "{second:2} s : image {}, dont tick {}, GPU {} ; écoulement {} dans son fil, {} \
             cellules, {late} images en retard, eau ralentie de {:.0} %, {:.1} \
             tours de dessin",
            now.image,
            now.tick,
            now.gpu,
            now.flow,
            now.cells,
            now.slowed * 100.0,
            now.turns
        ));
        out.push(now);
    }
    Ok(out)
}
