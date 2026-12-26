//! Reste de la phase 158, par le MCP : le vent freine la marche, penche les corps, emporte un
//! personnage au-delà de l'adhérence de ses semelles et soulève cheveux, jupe et cape.
//! La partie rendu demande un GPU ; sans GPU : ignorée, sauf si `SE_REQUIRE_GPU=1`.
//! `SE_SHOT_DIR=dossier` enregistre les captures.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use client::cloth_view::ClothSystem;
use client::people_view::PeopleSystem;
use glam::{DVec3, Mat4, Vec3};
use se_command::{CommandHistory, EntityId};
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
    root: PathBuf,
}

impl Session {
    fn new() -> Self {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics_components(&mut engine.registry).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_character::install_character(&mut engine).unwrap();
        se_anim::install_anim(&mut engine, root.clone(), true).unwrap();
        se_wind::install_wind(&mut engine);
        se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
        engine.world.insert_non_send(ClothSystem::new(root.clone()));
        let mut s = Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Linear),
            root,
        };
        s.create(json!({
            "Transform3d": { "translation": [0, -0.5, 0], "scale": [400, 1, 400] },
            "Model3d": { "model": "@cube", "tint": [0.4, 0.45, 0.4, 1.0] },
            "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } }
        }));
        s
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, req: &ScreenshotRequest| capturer.capture(engine, req);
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

    /// Marcheur de 1,8 m qui veut avancer à `wish` (m/s).
    fn walker(&mut self, at: [f32; 3], input: Value) -> u64 {
        self.create(json!({
            "Transform3d": { "translation": at },
            "CharacterController": { "config": {}, "input": input, "state": {} }
        }))
    }

    fn step(&mut self, ticks: u32) {
        self.call("step", json!({ "n": ticks })).unwrap();
    }

    fn wind(&mut self, speed: f32) {
        self.json(
            "set_wind",
            json!({ "speed": speed, "from": "ouest", "gusts": 0, "ground": "plaine" }),
        );
    }

    fn x(&mut self, id: u64) -> f64 {
        let world = &mut self.engine.world;
        let entity = se_command::entity_by_id(world, EntityId(id)).unwrap();
        let t = world.get::<se_ecs::Transform3d>(entity).unwrap();
        f64::from(t.translation.x)
    }

    fn body(&mut self, id: u64) -> Value {
        self.json("wind_state", json!({ "id": id }))["body"].clone()
    }

    fn shot(&mut self, name: &str) -> Result<(), String> {
        let args = json!({ "width": 480, "height": 480, "eye": [1.2, 1.6, -3.4],
            "look_at": [0.2, 1.0, 0] });
        let png = self
            .call("screenshot", args)?
            .into_iter()
            .find_map(|c| match c {
                ToolContent::Png(bytes) => Some(bytes),
                _ => None,
            });
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), png.unwrap()).unwrap();
        }
        Ok(())
    }
}

fn number(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("nombre attendu : {v}"))
}

#[test]
fn wind_slows_leans_and_carries_a_walker_away() {
    let mut s = Session::new();
    let into = s.walker([0.0, 0.0, 0.0], json!({ "wish": [-1.5, 0, 0] }));
    let with = s.walker([0.0, 0.0, 20.0], json!({ "wish": [1.5, 0, 0] }));
    let still = s.walker([0.0, 0.0, 40.0], json!({}));
    s.step(20);
    let calm = -s.x(into);
    assert!((calm - 1.5).abs() < 0.02, "{calm}");
    // 28 m/s à 10 m : environ 20 m/s à hauteur d'homme.
    s.wind(28.0);
    s.step(5);
    let (a, b) = (s.x(into), s.x(with));
    s.step(20);
    let (against, along) = (a - s.x(into), s.x(with) - b);
    let body = s.body(into);
    let push = number(&body["force"][0]) / number(&body["hold"]);
    println!("contre le vent {against:.2} m/s, dans le dos {along:.2} m/s : {body}");
    assert!((along - 1.5).abs() < 0.02);
    // Ce que retiennent les semelles ne pousse plus : 1,5 × (1 − F / G), l'air étant un peu
    // plus rapide pour qui marche contre lui.
    assert!(
        (against / (1.5 * (1.0 - push)) - 1.0).abs() < 0.15,
        "{against} {push}"
    );
    let lean = number(&body["lean_degrees"]).to_radians().tan();
    let force = number(&body["force"][0]);
    assert!(
        (lean - force / (75.0 * 9.81)).abs() < 0.01,
        "{lean} {force}"
    );
    assert!(
        s.x(still).abs() < 1e-3,
        "un vent de 20 m/s n'emporte personne"
    );

    // Tempête extrême : il glisse, moins vite accroupi.
    let low = s.walker([0.0, 0.0, 60.0], json!({ "crouch": true }));
    s.wind(70.0);
    s.step(400);
    let (fast, slow) = (s.body(still), s.body(low));
    println!("debout : {fast} ; accroupi : {slow}");
    assert_eq!(fast["slips"], true);
    let limit = number(&fast["air"][0]) - number(&fast["slip_speed"]);
    assert!(
        (number(&fast["blown"][0]) / limit - 1.0).abs() < 0.05,
        "{fast}"
    );
    assert!(number(&slow["blown"][0]) < 0.6 * limit, "{slow}");
    // Le vent tombe : tout le monde s'arrête.
    s.wind(0.0);
    s.step(60);
    let at = s.x(still);
    s.step(10);
    assert_eq!(s.x(still), at);
}

#[test]
fn a_storm_knocks_a_body_down_and_a_gale_only_bends_it() {
    let mut s = Session::new();
    let guard = s.create(json!({
        "Transform3d": { "translation": [0, 0, 0] }, "Model3d": { "model": "models/personnage.glb" },
        "Animator": { "clip": "repos" }, "ActiveRagdoll": {}
    }));
    let falls = |s: &mut Session| {
        let world = &mut s.engine.world;
        let entity = se_command::entity_by_id(world, EntityId(guard)).unwrap();
        let bones = se_anim::entity_joint_positions(world, entity).unwrap();
        let head = bones.iter().find(|(n, _)| n == "tete").unwrap().1;
        let rag = world
            .get::<se_anim::active_ragdoll::ActiveRagdoll>(entity)
            .unwrap();
        (rag.falls, head)
    };
    s.wind(28.0);
    s.step(100);
    let (fallen, head) = falls(&mut s);
    let body = s.body(guard);
    println!("coup de vent : tête {head}, {body}");
    assert_eq!(fallen, 0);
    let lean = f64::from((-head.x / head.y).atan().to_degrees());
    assert!(
        (lean - number(&body["lean_degrees"])).abs() < 2.5,
        "{lean} {body}"
    );
    s.wind(62.0);
    s.step(60);
    let (fallen, head) = falls(&mut s);
    println!(
        "ouragan : {fallen} chute(s), tête {head}, x = {}",
        s.x(guard)
    );
    assert!(fallen >= 1);
    assert!(head.is_finite());
    // Le vent tombe : il se relève.
    s.wind(3.0);
    s.step(240);
    let (_, head) = falls(&mut s);
    assert!(head.y > 1.4, "toujours au sol : {head}");
}

#[test]
fn hair_skirt_and_cape_fly_downwind() {
    let mut s = Session::new();
    s.create(json!({ "DirectionalLight": { "direction": [-0.5, -1.0, 0.6], "intensity": 3.0 } }));
    let dressed = s.json(
        "character_create",
        json!({ "seed": 4, "character": { "name": "Ada",
            "parts": { "corps": "corps_moyen", "tete": "tete_ovale", "yeux": "yeux_ronds",
                "cheveux": "cheveux_longs", "haut": "haut_pull", "bas": "bas_jupe",
                "chaussures": "chaussures_bottes" },
            "colors": { "cheveux": "#7a3b16", "bas": "#24508a", "haut": "#d8c9a8" } } }),
    )["id"]
        .as_u64()
        .unwrap();
    s.wind(0.0);
    s.step(2);
    if let Err(e) = s.shot("vent_calme") {
        assert!(
            std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"),
            "GPU requis : {e}"
        );
        eprintln!("rendu ignoré : {e}");
        return;
    }
    let entity = se_command::entity_by_id(&mut s.engine.world, EntityId(dressed)).unwrap();
    let hem = |s: &Session, slot: &str, share: f32| -> Option<Vec3> {
        let system = s.engine.world.get_non_send::<ClothSystem>().unwrap();
        assert!(system.last_error.is_none(), "{:?}", system.last_error);
        let gpu = s.capturer.gpu().unwrap();
        let mut points = system.positions(gpu, entity, slot).unwrap()?;
        assert!(points.iter().all(|p| p.is_finite()));
        // Dans le repère du corps, qui se penche contre le vent.
        let world = &s.engine.world;
        let field = world.get_resource::<se_wind::WindField>().unwrap();
        let body = world.get_entity(entity).unwrap();
        if let Some(lean) =
            se_anim::gale::character_lean(field, &body, &Mat4::IDENTITY, DVec3::ZERO)
        {
            let upright = lean.inverse();
            for p in &mut points {
                *p = upright.transform_point3(*p);
            }
        }
        // Le bas de la pièce : `share` = part des points comptés.
        points.sort_by(|a, b| a.y.total_cmp(&b.y));
        let count = (points.len() as f32 * share) as usize;
        Some(points[..count].iter().sum::<Vec3>() / count as f32)
    };
    // Les longueurs sont des mèches (phase 193) : leurs pointes suivent le vent.
    let sway = |s: &Session| {
        let people = s.engine.world.get_non_send::<PeopleSystem>().unwrap();
        people.sway(entity).unwrap()
    };
    // Sans vent, rien n'est simulé : l'image d'avant ne change pas.
    assert_eq!(hem(&s, "bas", 1.0), None);
    assert!(sway(&s).length() < 0.005, "{}", sway(&s));
    for speed in [8.0, 25.0, 45.0] {
        s.wind(speed);
        for _ in 0..3 {
            s.step(20);
            s.shot(&format!("vent_{speed}")).unwrap();
        }
        let (hair, skirt) = (sway(&s), hem(&s, "bas", 1.0).unwrap());
        println!("{speed} m/s : cheveux {hair}, jupe {skirt}");
        assert!(hair.x > 0.02 && skirt.x > 0.01, "{hair} {skirt}");
    }
}
