//! Validation phase 199, uniquement par MCP : une phrase donne un troupeau qui broute, écoute et
//! s'enfuit du même côté, une nuée mesurée comme une vraie, une meute qui chasse, une espèce
//! inventée. Rendu GPU réel ; sans GPU : images ignorées, sauf si `SE_REQUIRE_GPU=1`.
//! `SE_SHOT_DIR=dossier` enregistre les captures.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use glam::Vec3;
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::{HerdMember, Transform3d};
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
    capturer: Capturer,
    root: PathBuf,
}

impl Session {
    fn new() -> Self {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::install_physics3d(&mut engine, se_physics::Physics3dConfig::default()).unwrap();
        se_anim::install_anim(&mut engine, &root, true).unwrap();
        let errors = se_gameplay::install(
            &mut engine,
            se_gameplay::GameplayConfig::new(root.join("resources")),
        )
        .unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        se_liquid::install_liquids(&mut engine);
        se_heat::install_heat(&mut engine);
        se_script::register_script_component(&mut engine.registry).unwrap();
        let mut s = Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Linear),
            root,
        };
        // Même préréglage sur toutes les machines.
        s.ok("set_render_quality", json!({"quality": "low"}));
        s
    }

    fn ground(&mut self) {
        self.ok(
            "create_entity",
            json!({"components": {
                "Name": "sol",
                "Model3d": {"model": "@plan"},
                "Material3d": {"base_color": [0.075, 0.09, 0.03, 1.0], "roughness": 0.95},
                "Transform3d": {"translation": [0, 0, 0], "scale": [3000, 1, 3000]}
            }}),
        );
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let assets = self.root.clone();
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
                ToolContent::Text(t) => serde_json::from_str(t).ok(),
                _ => None,
            })
            .map(|v: Value| v.get("result").cloned().unwrap_or(v))
            .unwrap_or(Value::Null)
    }

    /// Capture ; `None` sans GPU.
    fn shot(
        &mut self,
        name: &str,
        (w, h): (u32, u32),
        eye: [f32; 3],
        look: [f32; 3],
    ) -> Option<ImageData> {
        let args = json!({ "width": w, "height": h, "eye": eye, "look_at": look });
        let reply = match self.call("screenshot", args) {
            Ok(reply) => reply,
            Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("test GPU ignoré : {e}");
                return None;
            }
            Err(e) => panic!("{name} : {e}"),
        };
        let png = reply
            .iter()
            .find_map(|c| match c {
                ToolContent::Png(bytes) => Some(bytes.clone()),
                _ => None,
            })
            .unwrap();
        if let (Ok(dir), false) = (std::env::var("SE_SHOT_DIR"), name.is_empty()) {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), &png).unwrap();
        }
        Some(ImageData::from_png_bytes(&png, name).unwrap())
    }

    fn player(&mut self, [x, z]: [f32; 2]) -> u64 {
        self.ok(
            "create_entity",
            json!({"components": {
                "Player": {"name": "Ana"}, "Transform3d": {"translation": [x, 0, z]}
            }}),
        )["id"]
            .as_u64()
            .unwrap()
    }
}

/// Animaux visibles du groupe `herd` : numéro et place.
fn members(s: &mut Session, herd: &Value) -> Vec<(u32, Vec3)> {
    let id = herd.as_u64().unwrap();
    let mut q = s.engine.world.query::<(&HerdMember, &Transform3d)>();
    let mut all: Vec<_> = q
        .iter(&s.engine.world)
        .filter(|(m, _)| m.herd == id)
        .map(|(m, t)| (m.index, t.translation))
        .collect();
    all.sort_by_key(|m| m.0);
    all
}

fn middle(all: &[(u32, Vec3)]) -> Vec3 {
    all.iter().map(|m| m.1).sum::<Vec3>() / all.len().max(1) as f32
}

fn doing(s: &mut Session, herd: &Value) -> String {
    s.ok("animals_state", json!({"entity": herd}))["groups"][0]["doing"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn put(s: &mut Session, id: u64, at: Vec3) {
    let e = se_gameplay::find_entity(&mut s.engine.world, se_command::EntityId(id)).unwrap();
    s.engine
        .world
        .get_mut::<Transform3d>(e)
        .unwrap()
        .translation = at;
}

/// Critère : « un troupeau de cerfs à l'orée du bois » broute, écoute et s'enfuit sans réglage.
#[test]
fn a_sentence_makes_a_herd_that_grazes_listens_and_flees() {
    let mut s = Session::new();
    s.ground();
    s.ok("set_time_of_day", json!({"hour": 9, "day_length": 0}));
    let made = s.ok(
        "animals_scene",
        json!({"phrase": "un troupeau de cerfs à l'orée du bois"}),
    );
    eprintln!("{made}");
    assert!(made["wood"].is_u64(), "un bois est planté : {made}");
    let group = &made["groups"][0];
    let herd = group["entity"].clone();
    for name in ["slip_mm", "trot_froude", "gallop_froude"] {
        assert_eq!(group["measures"][name]["ok"], true, "{name} : {group}");
    }
    let check = s.ok("animals_check", json!({"entity": herd}));
    assert_eq!(check["ok"], true, "{check}");
    // Un promeneur loin de là.
    let start = Vec3::new(0.0, 0.0, 130.0);
    let walker = s.player([start.x, start.z]);
    s.engine.run_ticks(100);
    let first = members(&mut s, &herd);
    assert_eq!(first.len(), 14);
    assert_eq!(doing(&mut s, &herd), "grazes");
    let mid = middle(&first);
    s.shot(
        "cerfs_broutent",
        (1280, 720),
        [mid.x + 9.0, 1.9, mid.z + 13.0],
        [mid.x, 1.0, mid.z],
    );
    s.engine.run_ticks(100);
    // Personne n'est dans son voisin.
    let calm = members(&mut s, &herd);
    for (i, a) in calm.iter().enumerate() {
        for b in &calm[i + 1..] {
            assert!(a.1.distance(b.1) > 0.7, "{a:?} {b:?}");
        }
    }

    // Il s'approche au pas : ils lèvent la tête avant de partir.
    let mut heard = None;
    let mut fled = None;
    let mut z = start.z;
    for tick in 0..2400 {
        z -= 1.3 * 0.05;
        put(&mut s, walker, Vec3::new(0.0, 0.0, z));
        s.engine.run_ticks(1);
        match doing(&mut s, &herd).as_str() {
            "listens" => heard = heard.or(Some((tick, z))),
            "flees" => {
                fled = Some((tick, z));
                break;
            }
            _ => {}
        }
    }
    eprintln!("écoute {heard:?}, fuite {fled:?}");
    let (heard, fled) = (heard.unwrap(), fled.unwrap());
    assert!(heard.0 + 20 < fled.0, "ils écoutent d'abord");
    let before = members(&mut s, &herd);
    s.engine.run_ticks(40);
    let mid = middle(&members(&mut s, &herd));
    s.shot(
        "cerfs_fuient",
        (1280, 720),
        [mid.x + 14.0, 2.2, mid.z + 10.0],
        [mid.x, 1.0, mid.z],
    );
    s.engine.run_ticks(30);
    let after = members(&mut s, &herd);
    let ways: Vec<Vec3> = before.iter().zip(&after).map(|(a, b)| b.1 - a.1).collect();
    let all = ways.iter().sum::<Vec3>().normalize();
    let along = ways.iter().filter(|w| w.normalize().dot(all) > 0.8).count();
    assert!(along >= 12, "{along} sur 14 fuient du même côté : {ways:?}");
    assert!(
        middle(&after).distance(middle(&before)) > 15.0,
        "ils courent"
    );
    // Le calme revient.
    put(&mut s, walker, Vec3::new(0.0, 0.0, 190.0));
    s.engine.run_ticks(260);
    assert_eq!(doing(&mut s, &herd), "grazes");
}

/// Critère : la même phrase rend la nuée et ses mesures.
#[test]
fn a_murmuration_comes_with_its_measures() {
    let mut s = Session::new();
    s.ground();
    s.ok("set_time_of_day", json!({"hour": 17, "day_length": 0}));
    let made = s.ok(
        "animals_scene",
        json!({"phrase": "une nuée de 2000 étourneaux", "hunted": true}),
    );
    eprintln!("{made}");
    let m = &made["groups"][0]["measures"];
    for name in ["followed", "nearest_m", "speed"] {
        assert_eq!(m[name]["ok"], true, "{name} : {m}");
    }
    assert_eq!(m["collisions"], false, "{m}");
    let check = s.ok("animals_check", json!({}));
    assert_eq!(check["ok"], true, "{check}");
    s.engine.run_ticks(100);
    s.shot("nuee", (1280, 720), [0.0, 2.0, 110.0], [0.0, 45.0, 0.0]);
    s.ok(
        "animals_scene",
        json!({"phrase": "un vol d'oies sauvages", "x": 0, "z": 0}),
    );
}

#[test]
fn wolves_hunt_and_an_invented_species_walks() {
    let mut s = Session::new();
    s.ground();
    s.ok("set_time_of_day", json!({"hour": 10, "day_length": 0}));
    let made = s.ok(
        "animals_scene",
        json!({"phrase": "une meute de six loups chasse vingt moutons", "seed": 3}),
    );
    let (wolves, sheep) = (
        made["groups"][0]["entity"].clone(),
        made["groups"][1]["entity"].clone(),
    );
    let mut hunted = false;
    let mut left = 20;
    for _ in 0..150 {
        s.engine.run_ticks(20);
        if doing(&mut s, &wolves) == "hunts" && !hunted {
            hunted = true;
            s.engine.run_ticks(60);
            let mid = middle(&members(&mut s, &sheep));
            s.shot(
                "loups_chassent",
                (1280, 720),
                [mid.x + 6.0, 5.0, mid.z + 20.0],
                [mid.x, 0.5, mid.z],
            );
        }
        left = s.ok("animals_state", json!({"entity": sheep}))["groups"][0]["count"]
            .as_u64()
            .unwrap();
        if left < 20 {
            break;
        }
    }
    assert!(hunted, "la meute chasse");
    assert!((17..20).contains(&left), "{left} moutons");

    let made = s.ok(
        "animals_scene",
        json!({"phrase": "des gloutouks rouges de 2,5 m et 900 kg à six pattes", "x": 300}),
    );
    let group = &made["groups"][0];
    assert_eq!(group["label"], "gloutouk", "{made}");
    assert_eq!(group["measures"]["slip_mm"]["ok"], true, "{made}");
    s.engine.run_ticks(40);
    let mid = middle(&members(&mut s, &group["entity"].clone()));
    s.shot(
        "gloutouks",
        (1280, 720),
        [mid.x + 9.0, 2.5, mid.z + 14.0],
        [mid.x, 1.2, mid.z],
    );
    let error = s.call("animals_scene", json!({"phrase": "une armoire"}));
    assert!(error.is_err_and(|e| e.contains("cerf")));
}

/// Un troupeau se range selon la taille de ses bêtes : ce doit être celle que l'on voit.
#[test]
fn a_herd_knows_the_size_of_the_beasts_on_screen() {
    let mut compared = 0;
    for kind in se_seasons::ANIMALS {
        let Some(shape) = se_anim::beast::BeastShape::of(kind.model) else {
            continue;
        };
        compared += 1;
        let herd = [kind.shoulder, kind.trunk[0], kind.trunk[1]];
        for (a, b) in herd
            .into_iter()
            .zip([shape.shoulder, shape.length, shape.girth])
        {
            assert!((a - b).abs() < 1e-3, "{} : {a} m et {b} m", kind.model);
        }
    }
    assert!(compared >= 6, "{compared} espèces comparées");
}
