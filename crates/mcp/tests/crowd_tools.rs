//! Phase 139, critère de validation refait uniquement par MCP : deux foules de 500 PNJ se
//! croisent dans une rue ; puis file d'attente, groupe, abri, réglage et annulation.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_command::CommandHistory;
use se_core::Engine;
use se_gameplay::GameplayConfig;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

struct Rig {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Rig {
    fn new() -> Self {
        let assets = std::env::temp_dir().join(format!("se_crowd_mcp_{}", std::process::id()));
        std::fs::create_dir_all(&assets).unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        se_script::register_script_component(&mut engine.registry).unwrap();
        se_physics::install_physics3d(&mut engine, se_physics::Physics3dConfig::default()).unwrap();
        se_nav::install_nav(&mut engine).unwrap();
        se_gameplay::install(&mut engine, GameplayConfig::new(assets.join("resources"))).unwrap();
        se_senses::install(&mut engine).unwrap();
        se_brain::talk::ecs::install_talk_engine(&mut engine, &assets).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            assets,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let (request, mut rx) = McpRequest::new("ia", tool, args);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.assets,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.try_recv().unwrap().map(|content| {
            content
                .into_iter()
                .find_map(|c| match c {
                    ToolContent::Text(t) => serde_json::from_str(&t).ok(),
                    ToolContent::Json(v) => Some(v),
                    ToolContent::Png(_) => None,
                })
                .unwrap_or(Value::Null)
        })
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
    }
}

fn ids(v: &Value) -> Vec<u64> {
    v["ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i.as_u64().unwrap())
        .collect()
}

#[test]
fn two_crowds_cross_by_mcp() {
    let n = if cfg!(debug_assertions) { 100 } else { 500 };
    let mut rig = Rig::new();
    rig.ok(
        "nav_build",
        json!({ "min": [-100, -6], "max": [100, 6], "cell_size": 0.25, "agent_radius": 0.3 }),
    );
    let mut sides = Vec::new();
    for (min, max, to) in [([-60, -5], [-8, 5], 75.0_f64), ([8, -5], [60, 5], -75.0)] {
        let out = rig.ok("crowd_spawn", json!({
            "count": n, "min": min, "max": max, "mode": "path", "wander": false, "seed": to.abs() as u64
        }));
        sides.push((ids(&out), to));
    }
    for (ids, to) in &sides {
        rig.ok(
            "crowd_goto",
            json!({ "ids": ids, "destination": [to, 0, 0], "spread": [22, 5] }),
        );
    }
    let (mut worst, mut stuck) = (0, 0);
    // Les derniers traversent quarante mètres de gens arrivés, un par mètre carré : 214 s.
    for second in 0..240 {
        rig.engine.run_ticks(20);
        if second < 5 {
            // Placés au hasard, certains apparaissent l'un sur l'autre.
            continue;
        }
        let status = rig.ok("crowd_status", json!({}));
        worst = worst.max(status["overlaps"].as_u64().unwrap());
        stuck = stuck.max(status["stuck"].as_u64().unwrap());
        assert_eq!(status["crowd"]["gave_up"], 0, "{status}");
        if status["arrived_at_least_once"] == json!(2 * n) {
            println!("croisés en {second} s, {stuck} arrêtés au plus");
            break;
        }
    }
    let status = rig.ok("crowd_status", json!({}));
    assert_eq!(status["arrived_at_least_once"], json!(2 * n), "{status}");
    assert_eq!(worst, 0, "chevauchements");
}

#[test]
fn queue_group_cover_and_style_by_mcp() {
    let mut rig = Rig::new();
    rig.ok(
        "nav_build",
        json!({ "min": [-30, -30], "max": [30, 30], "cell_size": 0.25, "agent_radius": 0.3 }),
    );
    let people = ids(&rig.ok(
        "crowd_spawn",
        json!({
            "count": 6, "min": [-12, 4], "max": [-4, 10], "wander": false, "seed": 3
        }),
    ));

    // Une file, servie dans l'ordre.
    let queue = rig.ok(
        "crowd_queue",
        json!({ "x": 0, "z": -5, "serve_s": 1, "exit": [15, 0, 0] }),
    );
    let queue = queue["result"]["queue"].clone();
    rig.ok("crowd_join", json!({ "queue": queue, "entities": people }));
    let mut longest = 0;
    for _ in 0..60 {
        rig.engine.run_ticks(20);
        let line = rig.ok("crowd_line", json!({ "queue": queue }));
        longest = longest.max(line["result"]["waiting"].as_array().unwrap().len());
    }
    let line = rig.ok("crowd_line", json!({ "queue": queue }));
    assert_eq!(line["result"]["served"], 6, "{line}");
    assert!(longest >= 2, "file de {longest}");

    // Un groupe suit son chef.
    let group = rig.ok("crowd_group", json!({ "entities": people }));
    assert_eq!(group["result"]["leader"], json!(people[0]));
    rig.ok(
        "crowd_goto",
        json!({ "ids": [people[0]], "destination": [-20, 0, 20] }),
    );
    rig.engine.run_ticks(20 * 45);
    let at = |rig: &mut Rig, id: u64| -> [f64; 3] {
        let e = rig.ok("get_component", json!({ "id": id, "name": "Transform3d" }));
        serde_json::from_value(e["translation"].clone()).unwrap()
    };
    let lead = at(&mut rig, people[0]);
    assert!(
        (lead[0] + 20.0).hypot(lead[2] - 20.0) < 1.5,
        "chef en {lead:?}"
    );
    for id in &people[1..] {
        let p = at(&mut rig, *id);
        let d = (p[0] - lead[0]).hypot(p[2] - lead[2]);
        assert!(d < 4.0, "{id} à {d} m du chef");
    }
    let left = rig.ok("crowd_leave", json!({ "entities": people }));
    assert_eq!(left["result"]["left"], 6);
    rig.ok("undo", json!({}));
    assert_eq!(rig.ok("crowd_status", json!({}))["in_groups"], 6, "annulé");

    // Un abri derrière un mur.
    let wall = json!({ "components": {
        "Transform3d": { "translation": [-14, 1.5, 20] },
        "Collider3d": { "shape": { "box": { "half_extents": [0.3, 1.5, 3] } } }
    }});
    rig.ok("create_entity", wall);
    let enemy = rig.ok(
        "create_entity",
        json!({ "components": {
            "Transform3d": { "translation": [0, 0, 20] }
        }}),
    );
    let enemy = enemy["id"].clone();
    rig.engine.run_ticks(2);
    let found = rig.ok(
        "crowd_find_cover",
        json!({ "entity": people[0], "from": [enemy] }),
    );
    assert_eq!(found["result"]["found"], true, "{found}");
    assert!(
        found["result"]["position"][0].as_f64().unwrap() < -14.3,
        "{found}"
    );
    rig.ok(
        "crowd_take_cover",
        json!({ "entities": [people[0]], "from": [enemy] }),
    );
    rig.engine.run_ticks(20 * 12);
    let covers = rig.ok("crowd_status", json!({}))["covers"].clone();
    assert!(
        covers.get("exposed").is_none() && !covers.as_object().unwrap().is_empty(),
        "{covers}"
    );

    // Réglage de l'évitement, annulable.
    rig.ok("crowd_style", json!({ "keep_side": -1, "horizon": 3 }));
    rig.engine.run_ticks(1);
    let horizon = |rig: &Rig| {
        rig.engine
            .world
            .resource::<se_nav::NavWorld>()
            .settings
            .horizon
    };
    assert_eq!(horizon(&rig), 3.0);
    rig.ok("undo", json!({}));
    rig.engine.run_ticks(1);
    assert_eq!(horizon(&rig), 2.0);

    // Les erreurs disent quoi faire.
    let e = rig
        .call(
            "crowd_join",
            json!({ "queue": people[0], "entities": people }),
        )
        .unwrap_err();
    assert!(e.contains("crowd.queue"), "{e}");
    let e = rig.call("crowd_queue", json!({})).unwrap_err();
    assert!(e.contains("position"), "{e}");
}

/// Défauts vus dans la démo : les passants glissaient tous pareils, ou marchaient à travers
/// les murs sans obéir à `crowd_goto`.
#[test]
fn spawned_passers_by_walk_look_different_and_obey() {
    let mut rig = Rig::new();
    rig.assets = rig.assets.join("passants");
    std::fs::create_dir_all(&rig.assets).unwrap();
    se_anim::install_anim(&mut rig.engine, &rig.assets, true).unwrap();
    rig.ok("nav_build", json!({ "min": [-30, -30], "max": [30, 30] }));
    let part = |rig: &mut Rig, id: u64, name: &str| {
        let world = &mut rig.engine.world;
        let e = se_command::entity_by_id(world, se_command::EntityId(id)).unwrap();
        let all = rig.engine.registry.serialize_entity(world, e).unwrap();
        all.get(name).cloned().unwrap_or(Value::Null)
    };
    let animated = "models/personnage_lod0.glb";
    let crowd = ids(&rig.ok("crowd_spawn", json!({ "count": 12, "model": animated })));
    let looks: std::collections::BTreeSet<String> = crowd
        .iter()
        .map(|id| part(&mut rig, *id, "CrowdLook").to_string())
        .collect();
    assert_eq!(looks.len(), 12, "{looks:?}");
    rig.engine.run_ticks(60);
    let walking = crowd
        .iter()
        .filter(|id| part(&mut rig, **id, "Animator")["clip"] == "marche")
        .count();
    assert!(walking >= 8, "{walking} sur 12");
    // Le PNJ du kit n'a pas de clip : rien de plus qu'avant.
    let plain = ids(&rig.ok("crowd_spawn", json!({ "count": 2 })));
    assert!(part(&mut rig, plain[0], "Animator").is_null());

    let made = rig.ok("crowd_spawn_unique", json!({ "count": 10, "area": 20 }));
    assert_eq!(made["navigation"], true, "{made}");
    let world = &mut rig.engine.world;
    let unique: Vec<u64> = world
        .query::<(&se_command::EntityId, &se_ecs::Name, &se_nav::NavAgent)>()
        .iter(world)
        .filter(|(_, name, _)| name.0.starts_with("passant_"))
        .map(|(id, ..)| id.0)
        .collect();
    assert_eq!(unique.len(), 10);
    assert!(part(&mut rig, unique[0], "Stroll").is_null());
    rig.ok(
        "crowd_goto",
        json!({ "ids": unique, "destination": [20, 0, 20], "spread": [4, 4] }),
    );
    rig.engine.run_ticks(20 * 60);
    for id in &unique {
        let at = part(&mut rig, *id, "Transform3d")["translation"].clone();
        let far = (at[0].as_f64().unwrap() - 20.0).hypot(at[2].as_f64().unwrap() - 20.0);
        assert!(far < 7.0, "{id} est à {far:.1} m");
    }
}
