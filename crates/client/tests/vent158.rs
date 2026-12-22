//! Critère de la phase 158 rejoué par MCP : un panneau de 1 m² reçoit environ 290 N à 20 m/s,
//! une caisse légère s'envole en tempête et une lourde reste, un mur abrite, et l'herbe, un
//! drapeau et la fumée penchent du même côté au même moment.
//! La partie rendu demande un GPU ; sans GPU : ignorée, sauf si `SE_REQUIRE_GPU=1`.
//! `SE_SHOT_DIR=dossier` enregistre les captures.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use client::flag_view::FlagSystem;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::{ImageData, TextureFilter};
use serde_json::{Value, json};

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Option<Capturer>,
    root: PathBuf,
}

impl Session {
    fn new(name: &str) -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics_components(&mut engine.registry).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_liquid::install_liquids(&mut engine);
        se_wind::install_wind(&mut engine);
        se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
        let root = std::env::temp_dir().join(format!("se-vent158-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: None,
            root,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let capturer = &mut self.capturer;
        let mut capture = |engine: &mut Engine, req: &ScreenshotRequest| match capturer {
            Some(c) => c.capture(engine, req),
            None => Err("pas de GPU".to_owned()),
        };
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.root,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.blocking_recv().unwrap()
    }

    fn json(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
            .into_iter()
            .find_map(|c| match c {
                ToolContent::Json(v) => Some(v),
                ToolContent::Text(t) => serde_json::from_str(&t).ok(),
                ToolContent::Png(_) => None,
            })
            .unwrap()
    }

    fn create(&mut self, components: Value) -> u64 {
        self.json("create_entity", json!({ "components": components }))["id"]
            .as_u64()
            .unwrap()
    }

    fn solid(&mut self, at: [f32; 3], size: [f32; 3], mass: Option<f32>) -> u64 {
        let density = mass.map_or(1.0, |m| m / size.iter().product::<f32>());
        // Le collisionneur suit l'échelle.
        let mut parts = json!({
            "Transform3d": { "translation": at, "scale": size },
            "Model3d": { "model": "@cube" },
            "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } }, "density": density }
        });
        if mass.is_some() {
            parts["RigidBody3d"] = json!({});
        }
        self.create(parts)
    }

    fn step(&mut self, ticks: u32) {
        self.call("step", json!({ "n": ticks })).unwrap();
    }

    fn place(&mut self, id: u64) -> [f64; 3] {
        let world = &mut self.engine.world;
        let entity = se_command::entity_by_id(world, se_command::EntityId(id)).unwrap();
        let t = world.get::<se_ecs::Transform3d>(entity).unwrap();
        t.translation.to_array().map(f64::from)
    }

    fn shot(&mut self, name: &str, [width, height]: [u32; 2]) -> ImageData {
        let args =
            json!({ "width": width, "height": height, "eye": [0, 2.2, 9], "look_at": [0, 1.4, 0] });
        let png = self
            .call("screenshot", args)
            .unwrap()
            .into_iter()
            .find_map(|c| match c {
                ToolContent::Png(bytes) => Some(bytes),
                _ => None,
            })
            .unwrap();
        if let Ok(dir) = std::env::var("SE_SHOT_DIR")
            && !name.is_empty()
        {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), &png).unwrap();
        }
        ImageData::from_png_bytes(&png, name).unwrap()
    }

    /// `false` : pas de GPU, la partie rendu est ignorée.
    fn gpu(&mut self) -> bool {
        self.capturer = Some(Capturer::new(self.root.clone(), TextureFilter::Nearest));
        match self.call("screenshot", json!({ "width": SIZE[0], "height": SIZE[1] })) {
            Ok(_) => true,
            Err(e) => {
                assert!(
                    std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"),
                    "GPU requis (SE_REQUIRE_GPU=1) : {e}"
                );
                eprintln!("rendu ignoré : {e}");
                false
            }
        }
    }
}

#[test]
fn a_panel_crates_and_a_wall_through_the_mcp() {
    let mut s = Session::new("poussee");
    s.json(
        "set_wind",
        json!({ "speed": 20, "from": "ouest", "gusts": 0 }),
    );
    s.solid([0.0, -0.5, 0.0], [400.0, 1.0, 400.0], None);
    // Panneau de 1 m² à 10 m du sol, tenu par son poids le temps d'un tick.
    let panel = s.solid([0.0, 10.0, 60.0], [0.02, 1.0, 1.0], Some(2000.0));
    s.step(1);
    let force = s.json("wind_state", json!({ "id": panel }));
    let newtons = force["body"]["force"][0].as_f64().unwrap();
    println!("panneau : {newtons:.1} N");
    assert!((newtons / 290.0 - 1.0).abs() < 0.05, "{force}");

    s.json("set_wind", json!({ "beaufort": 11, "gusts": 1 }));
    let light = s.solid([-150.0, 0.5, -5.0], [1.0; 3], Some(4.5));
    let heavy = s.solid([-150.0, 0.5, 5.0], [1.0; 3], Some(700.0));
    s.step(200);
    let (l, h) = (s.place(light), s.place(heavy));
    println!("carton : {l:?} ; chêne : {h:?}");
    assert!(l[0] > -100.0, "{l:?}");
    assert!((h[0] + 150.0).abs() < 0.01, "{h:?}");

    let wall = s.solid([0.0, 1.5, 0.0], [0.2, 3.0, 16.0], None);
    let probe = json!({ "at": [[4, 1, 0], [4, 1, 40]] });
    s.step(80);
    let measured = s.json("wind_state", probe.clone())["at"].clone();
    let mean = |v: &Value, i: usize| v[i]["mean_speed"].as_f64().unwrap();
    println!(
        "derrière le mur {} m/s, à découvert {} m/s",
        mean(&measured, 0),
        mean(&measured, 1)
    );
    assert!(mean(&measured, 0) < 0.5 * mean(&measured, 1), "{measured}");
    let roar = |i: usize| measured[i]["sound"]["roar"].as_f64().unwrap();
    assert!(
        roar(0) < 0.3 * roar(1),
        "le vent s'entend moins à l'abri : {measured}"
    );
    s.json("delete_entity", json!({ "id": wall, "confirm": true }));
    s.step(80);
    let measured = s.json("wind_state", probe)["at"].clone();
    assert!(mean(&measured, 0) > 0.7 * mean(&measured, 1), "{measured}");
}

const SIZE: [u32; 2] = [480, 320];

fn light(image: &ImageData, x: u32, y: u32) -> [f32; 3] {
    let i = ((y * image.width() + x) * 4) as usize;
    [0, 1, 2].map(|k| f32::from(image.rgba()[i + k]))
}

/// Inclinaison des brins : signe du produit des gradients (tenseur de structure).
/// Plus grand que 0 : le haut penche vers la droite de l'image.
fn grass_tilt(image: &ImageData) -> f32 {
    let (w, h) = (image.width(), image.height());
    let green = |x: u32, y: u32| light(image, x, y)[1];
    let (mut cross, mut sum) = (0.0, 0.0);
    for y in h * 72 / 100..h * 95 / 100 {
        for x in w * 2 / 100..w * 98 / 100 {
            let gx = green(x + 1, y) - green(x - 1, y);
            let gy = green(x, y - 1) - green(x, y + 1);
            cross -= gx * gy;
            sum += gx * gx + gy * gy;
        }
    }
    cross / sum.max(1.0)
}

/// Milieu en X (0 à 1) des pixels retenus par `keep`.
fn middle(image: &ImageData, keep: impl Fn([f32; 3]) -> bool) -> Option<f32> {
    let (mut sum, mut count) = (0.0, 0.0);
    for y in 0..image.height() * 7 / 10 {
        for x in 0..image.width() {
            if keep(light(image, x, y)) {
                sum += x as f32;
                count += 1.0;
            }
        }
    }
    (count > 10.0).then(|| sum / count / image.width() as f32)
}

#[test]
fn grass_flag_and_smoke_lean_the_same_way_at_the_same_time() {
    let mut s = Session::new("penche");
    // Avant de remplir la scène : toute erreur qui suit est un vrai défaut.
    if !s.gpu() {
        return;
    }
    s.json("set_time_of_day", json!({ "hour": 12 }));
    s.create(json!({
        "Transform3d": { "translation": [0, 0, 0], "scale": [80, 1, 80] },
        "Model3d": { "model": "@plan" }
    }));
    s.create(json!({
        "Transform3d": { "translation": [0, 0, 2] },
        "GrassField": { "area": [16, 8], "height": 0.6, "density": 60 }
    }));
    let flag = s.json(
        "wind_cloth",
        json!({ "position": [-1.5, 3.4, 0], "size": [1.5, 1.0], "colors": [[0.7, 0, 0]] }),
    )["id"]
        .as_u64()
        .unwrap();
    s.create(json!({
        "Transform3d": { "translation": [2.2, 0.8, 0] },
        "ParticleEmitter": {
            "rate": 60, "max_particles": 400, "lifetime": [0.7, 0.9], "speed": [0.8, 1.2],
            "gravity": [0, 0.5, 0], "drag": 2.0, "size": [0.12, 0.4],
            "color_start": [1, 0, 1, 1], "color_end": [1, 0, 1, 0.6], "blend": "alpha"
        }
    }));
    let mut tilts = Vec::new();
    for (name, from) in [("ouest", "ouest"), ("est", "est")] {
        s.json("set_wind", json!({ "speed": 9, "from": from }));
        // Les particules avancent d'un soixantième de seconde par image.
        for n in 0..60 {
            if n % 3 == 0 {
                s.step(1);
            }
            s.shot("", SIZE);
        }
        let image = s.shot(&format!("vent158_{name}"), SIZE);
        let grass = grass_tilt(&image);
        let smoke = middle(&image, |[r, g, b]| r > g + 40.0 && b > g + 40.0);
        let entity =
            se_command::entity_by_id(&mut s.engine.world, se_command::EntityId(flag)).unwrap();
        let system = s.engine.world.remove_non_send::<FlagSystem>().unwrap();
        let gpu = s.capturer.as_ref().unwrap().gpu().unwrap();
        let cloth = system.positions(gpu, entity).unwrap().unwrap();
        s.engine.world.insert_non_send(system);
        let reach = cloth.iter().map(|p| p.x + 1.5).sum::<f32>() / cloth.len() as f32;
        println!("vent d'{name} : herbe {grass:+.3}, drapeau {reach:+.2} m, fumée {smoke:?}");
        // L'image montre bien le tissu simulé, pas sa forme de départ.
        let shown = middle(&image, |[r, g, b]| r > 2.0 * g + 15.0 && r > 2.0 * b + 15.0).unwrap();
        println!("drapeau dans l'image : {shown:.3}");
        tilts.push((grass, reach, smoke.unwrap(), shown));
    }
    let [(g1, f1, s1, i1), (g2, f2, s2, i2)] = tilts[..] else {
        unreachable!()
    };
    assert!(g1 > 0.0 && g2 < 0.0, "herbe : {g1} puis {g2}");
    assert!(f1 > 0.4 && f2 < -0.4, "drapeau : {f1} puis {f2}");
    assert!(i1 > i2 + 0.05, "drapeau dans l'image : {i1} puis {i2}");
    assert!(s1 > s2 + 0.1, "fumée : {s1} puis {s2}");
}
