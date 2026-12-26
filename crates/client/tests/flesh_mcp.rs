//! Phase 181 par MCP, sans réglage : « fais tomber ce personnage dans l'escalier et montre ses
//! muscles », et les sept chutes de référence. Captures avec `SE_SHOT_DIR=dossier`.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use glam::Vec3;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::TextureFilter;
use serde_json::{Value, json};

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
    assets: PathBuf,
}

impl Session {
    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let assets = self.assets.clone();
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, req: &ScreenshotRequest| capturer.capture(engine, req);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &assets,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.blocking_recv().unwrap()
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        let reply = self
            .call(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"));
        reply
            .iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => serde_json::from_str::<Value>(t).ok(),
                _ => None,
            })
            .unwrap_or(Value::Null)
    }

    /// Image d'un outil : sans GPU, sautée, sauf si `SE_REQUIRE_GPU=1`.
    fn shot(&mut self, name: &str, tool: &str, args: Value) {
        let Ok(dir) = std::env::var("SE_SHOT_DIR") else {
            return;
        };
        match self.call(tool, args) {
            Ok(reply) => {
                for c in reply {
                    if let ToolContent::Png(png) = c {
                        std::fs::create_dir_all(&dir).unwrap();
                        let path = PathBuf::from(&dir).join(format!("{name}.png"));
                        std::fs::write(path, png).unwrap();
                    }
                }
            }
            Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("capture ignorée (pas de GPU) : {e}");
            }
            Err(e) => panic!("GPU requis : {e}"),
        }
    }

    fn create(&mut self, components: Value) -> u64 {
        self.ok("create_entity", json!({ "components": components }));
        let name = components["Name"].as_str().unwrap().to_owned();
        self.id_of(&name)
    }

    fn id_of(&mut self, name: &str) -> u64 {
        let world = &mut self.engine.world;
        let mut q = world.query::<(&se_command::EntityId, &se_ecs::Name)>();
        q.iter(world).find(|(_, n)| n.0 == name).unwrap().0.0
    }
}

fn session() -> Session {
    let assets = std::env::temp_dir().join(format!(
        "se_phase181_{}_{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(assets.join("models")).unwrap();
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/models");
    std::fs::copy(
        source.join("personnage.glb"),
        assets.join("models/personnage.glb"),
    )
    .unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    se_nav::install_nav(&mut engine).unwrap();
    se_anim::install_anim(&mut engine, assets.clone(), true).unwrap();
    Session {
        engine,
        history: CommandHistory::default(),
        run: RunState { paused: true },
        log: McpLog::default(),
        capturer: Capturer::new(assets.clone(), TextureFilter::Linear),
        assets,
    }
}

fn sun(s: &mut Session) {
    s.create(json!({ "Name": "soleil",
        "DirectionalLight": { "direction": [-0.5, -1.0, -0.4], "intensity": 3.0 } }));
}

/// Compare une mesure à celle de la vidéo ; `part` : écart admis.
fn near(got: &Value, wanted: &Value, part: f64, what: &str, wrong: &mut Vec<String>) {
    let (got, wanted) = (got.as_f64().unwrap(), wanted.as_f64().unwrap());
    let gap = got / wanted - 1.0;
    let line = format!("{what} : {got:.2} pour {wanted:.2} ({:+.0} %)", gap * 100.0);
    println!("  {line}");
    if gap.abs() > part {
        wrong.push(line);
    }
}

#[test]
fn the_seven_falls_play_from_one_call() {
    let mut wrong = Vec::new();
    for fall in se_anim::ReferenceFall::ALL {
        println!("{}", fall.id());
        let mut s = session();
        sun(&mut s);
        let started = s.ok("body_fall", json!({"fall": fall.id()}));
        let id = started["id"].as_u64().unwrap();
        let ticks = started["ticks"].as_u64().unwrap();
        for n in 0..5 {
            s.ok("step", json!({"n": ticks / 5}));
            let mut args = started["camera"].clone();
            args["width"] = json!(960);
            s.shot(&format!("{}_{n}", fall.id()), "screenshot", args);
            for (name, views) in [
                ("vues", json!(["skin", "muscles", "bones"])),
                ("dedans", json!(["strain", "inside"])),
            ] {
                let args = json!({ "id": id, "views": views, "width": 1280, "height": 720 });
                s.shot(&format!("{}_{name}_{n}", fall.id()), "body_views", args);
            }
        }
        let m = s.ok("body_measure", json!({"id": id}));
        let wanted = &started["reference"];
        for (key, video, part) in [
            ("peak_pelvis_speed", "pelvis_speed", 0.15),
            ("peak_ground_force_n", "ground_force_n", 0.30),
        ] {
            let what = format!("{}, {video}", fall.id());
            near(&m[key], &wanted[video], part, &what, &mut wrong);
        }
        println!("  chair : {} mm", m["peak_deformation_mm"]);
        assert!(m["peak_deformation_mm"].as_f64().unwrap() > 5.0);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// « Fais tomber ce personnage dans l'escalier et montre ses muscles », sur un personnage déjà là.
#[test]
fn an_imported_character_falls_and_shows_its_muscles() {
    let mut s = session();
    sun(&mut s);
    let id = s.create(json!({ "Name": "Ana", "Transform3d": {},
        "Model3d": { "model": "models/personnage.glb" } }));
    let before = s.call("body_measure", json!({"id": id})).unwrap_err();
    assert!(before.contains("body_study"), "{before}");
    let started = s.ok(
        "body_fall",
        json!({"fall": "stairs", "id": id, "view": "muscles"}),
    );
    assert_eq!(started["id"].as_u64().unwrap(), id);
    s.ok("step", json!({"n": 24}));
    s.shot("ana_muscles", "body_views", json!({"id": id}));
    s.ok("step", json!({"n": 60}));
    let m = s.ok("body_measure", json!({"id": id, "muscles": 5}));
    assert!(m["peak_pelvis_speed"].as_f64().unwrap() > 3.0, "{m}");
    assert!(m["peak_ground_force_n"].as_f64().unwrap() > 3_000.0, "{m}");
    assert!(m["peak_deformation_mm"].as_f64().unwrap() > 10.0, "{m}");
    assert_eq!(m["muscles"].as_array().unwrap().len(), 5);
    assert_eq!(m["limbs"].as_array().unwrap().len(), 15);

    // Corpulence et fermeté se règlent, se relisent et s'annulent.
    let set = s.ok("body_flesh", json!({"id": id, "corpulence": 1.6}));
    assert_eq!(set["corpulence"], json!(1.6));
    let wrong = s.call("body_flesh", json!({"id": id, "corpulence": 9}));
    assert!(wrong.unwrap_err().contains("corpulence"));
    s.ok("undo", json!({}));
    let again = s.ok("body_flesh", json!({"id": id, "firmness": 2}));
    assert_eq!(again["corpulence"], json!(1.0));

    s.ok("body_study", json!({"id": id, "off": true}));
    assert!(s.call("body_measure", json!({"id": id})).is_err());
}

/// Images d'un film de chaque chute dans `SE_FILM_DIR`, en vitesse réelle puis au ralenti.
#[test]
#[ignore = "écrit des images à regarder"]
fn film_the_seven_falls() {
    let dir = PathBuf::from(std::env::var("SE_FILM_DIR").expect("SE_FILM_DIR=dossier"));
    let only = std::env::var("SE_FALL").ok();
    let falls = se_anim::ReferenceFall::ALL.into_iter();
    for fall in falls.filter(|f| only.as_deref().is_none_or(|o| o == f.id())) {
        for (name, views, slow) in [
            ("reel", ["skin", "muscles", "bones"].as_slice(), 1.0),
            ("ralenti", ["strain", "inside"].as_slice(), 5.0),
        ] {
            let mut s = session();
            sun(&mut s);
            let started = s.ok("body_fall", json!({"fall": fall.id()}));
            // Les murs gris de la salle de la vidéo.
            for (n, at, scale) in [
                (0, [0.0, -0.1, -2.0], [24.0, 0.2, 24.0]),
                (1, [-6.5, 4.0, -4.0], [0.2, 9.0, 24.0]),
                (2, [0.0, 4.0, -13.0], [16.0, 9.0, 0.2]),
                (3, [0.0, 4.0, 8.0], [16.0, 9.0, 0.2]),
            ] {
                s.create(json!({ "Name": format!("mur {n}"),
                    "Transform3d": { "translation": at, "scale": scale },
                    "Model3d": { "model": "models/building/cube.glb", "tint": [0.10, 0.105, 0.115, 1.0] } }));
            }
            let id = started["id"].as_u64().unwrap();
            let aim = |k: &str| serde_json::from_value::<[f32; 3]>(started["camera"][k].clone());
            let away = Vec3::from(aim("eye").unwrap()) - Vec3::from(aim("look_at").unwrap());
            let away = away.normalize() * 3.1;
            let mut at: Option<Vec3> = None;
            let ticks = started["ticks"].as_u64().unwrap();
            // Au ralenti : du départ de la chute jusqu'après le choc.
            let (skip, count) = if slow > 1.0 {
                (12, 25 * 6)
            } else {
                (0, ticks * 25 / 20)
            };
            s.ok("step", json!({"n": skip.max(1)}));
            let out = dir.join(fall.id()).join(name);
            std::fs::create_dir_all(&out).unwrap();
            let mut table = Vec::new();
            for k in 0..count {
                // La vue suit le milieu du corps, sans à-coup.
                let world = &mut s.engine.world;
                let entity = se_command::entity_by_id(world, se_command::EntityId(id)).unwrap();
                let joints = se_anim::entity_joint_positions(world, entity).unwrap();
                let middle = joints.iter().map(|(_, p)| *p).sum::<Vec3>() / joints.len() as f32;
                let part = 0.12 / slow;
                let look = at.map_or(middle, |a| a.lerp(middle, part));
                at = Some(look);
                let args = json!({ "id": id, "views": views, "width": 960, "height": 540,
                    "eye": (look + away).to_array(), "look_at": look.to_array() });
                let reply = s.call("body_views", args).unwrap();
                for c in reply {
                    if let ToolContent::Png(png) = c {
                        std::fs::write(out.join(format!("{k:03}.png")), png).unwrap();
                    }
                }
                table.push(s.ok("body_measure", json!({"id": id, "muscles": 0})));
                let step = std::time::Duration::from_secs_f32(1.0 / (25.0 * slow));
                s.engine.advance(step);
            }
            std::fs::write(out.join("mesures.json"), json!(table).to_string()).unwrap();
        }
    }
}

/// Phase 213 : « compare la chair exacte et la chair apprise ».
#[test]
fn exact_and_learned_flesh_are_compared_in_one_call() {
    let mut s = session();
    sun(&mut s);
    let id = s.ok("body_fall", json!({"fall": "flat"}))["id"].clone();
    s.ok("step", json!({"n": 40}));
    let found = s.ok(
        "body_compare",
        json!({"id": id, "width": 640, "height": 360}),
    );
    println!("{found:#}");
    let number = |a: &str, b: &str| found[a][b].as_f64().unwrap();
    assert!(number("gap_mm", "95_percent") < 2.0, "{found:#}");
    assert!(number("cpu_us", "learned") < number("cpu_us", "exact"));
    s.shot("213-compare", "body_compare", json!({"id": id}));
    // La bascule « calcul exact », puis un nom faux.
    let set = s.ok("body_flesh", json!({"id": id, "calc": "exact"}));
    assert_eq!(set["calc"], "exact");
    let wrong = s.call("body_flesh", json!({"id": id, "calc": "magique"}));
    assert!(wrong.unwrap_err().contains("auto, exact, learned"));
}
