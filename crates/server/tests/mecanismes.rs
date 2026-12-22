//! Validation de la phase 116, entièrement par MCP : une porte, un pont de corde et une grue
//! fonctionnent ; un projectile à 300 m/s ne traverse pas un mur de 10 cm.
//!
//! `cargo test -p server --test mecanismes -- --nocapture`

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use se_command::CommandHistory;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_net::ServerConfig;
use serde_json::{Value, json};
use server::GameServer;

struct Ai {
    game: GameServer,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Ai {
    /// Un serveur avec un sol plat dont le dessus est à y = 0.
    fn new(name: &str) -> Self {
        let assets = std::env::temp_dir().join(format!("se_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(assets.join("scenes")).unwrap();
        let scene = assets.join("scenes/champ.sescene");
        std::fs::write(&scene, r#"{ "version": 2, "entities": [] }"#).unwrap();
        let config = ServerConfig {
            bind: [127, 0, 0, 1].into(),
            port: 0,
            scene: Some(scene),
            ..ServerConfig::default()
        };
        let mut ai = Self {
            game: GameServer::new(&config).unwrap(),
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets,
        };
        ai.entity(json!({
            "Name": "sol", "Transform3d": { "translation": [0, -0.5, 0] },
            "Collider3d": { "shape": { "box": { "half_extents": [100, 0.5, 100] } } }
        }));
        ai
    }

    fn try_call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let (request, mut reply) = McpRequest::new("ia", tool, args);
        let mut context = ToolContext {
            engine: &mut self.game.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: Path::new(&self.assets),
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut context, request);
        let content = reply.try_recv().unwrap()?;
        Ok(match content.into_iter().next() {
            Some(ToolContent::Json(v)) => v,
            Some(ToolContent::Text(t)) => serde_json::from_str(&t).unwrap_or(Value::String(t)),
            _ => Value::Null,
        })
    }

    fn call(&mut self, tool: &str, args: Value) -> Value {
        self.try_call(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"))
    }

    fn entity(&mut self, components: Value) -> u64 {
        let out = self.call("create_entity", json!({ "components": components }));
        out["id"].as_u64().unwrap()
    }

    fn seconds(&mut self, seconds: f32) {
        for _ in 0..(seconds * 20.0).round() as u32 {
            self.game.tick();
        }
    }

    fn component(&mut self, id: u64, name: &str) -> Value {
        let c = self.call("get_component", json!({ "id": id, "component": name }));
        c[name].clone()
    }

    fn position(&mut self, id: u64) -> glam::Vec3 {
        let t = self.component(id, "Transform3d");
        serde_json::from_value(t["translation"].clone()).unwrap()
    }

    /// État de la première articulation d'une entité.
    fn joint(&mut self, id: u64) -> Value {
        self.call("joint_list", json!({ "id": id }))["joints"][0]["state"].clone()
    }

    fn joint_at(&mut self, id: u64) -> f64 {
        self.joint(id)["position"].as_f64().unwrap()
    }

    /// Toutes les articulations tiennent : écart maximal (m).
    fn worst_gap(&mut self) -> f64 {
        let list = self.call("joint_list", json!({}));
        let joints = list["joints"].as_array().unwrap();
        joints
            .iter()
            .map(|j| j["state"]["error"].as_f64().unwrap())
            .fold(0.0, f64::max)
    }

    fn crate_at(&mut self, at: [f64; 3], half: f64, mass: f64) -> u64 {
        self.entity(json!({
            "Name": "caisse", "Transform3d": { "translation": at }, "RigidBody3d": {},
            "Collider3d": { "shape": { "box": { "half_extents": [half, half, half] } },
                "density": mass / (8.0 * half.powi(3)) }
        }))
    }
}

impl Drop for Ai {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.assets);
    }
}

#[test]
fn une_porte_s_ouvre_se_ferme_et_cede_a_une_poussee() {
    let mut ai = Ai::new("porte");
    let door = ai.call(
        "mechanism_create",
        json!({ "kind": "door", "position": [0, 0, 0] }),
    )["door"]
        .as_u64()
        .unwrap();
    ai.seconds(2.0);
    assert!(ai.joint_at(door).abs() < 0.5, "la porte bouge toute seule");

    // Le moteur l'ouvre à 90° : le panneau tourne autour de son gond.
    ai.call(
        "joint_set",
        json!({ "id": door, "motor": { "position": 90 } }),
    );
    ai.seconds(3.0);
    let angle = ai.joint_at(door);
    let at = ai.position(door);
    println!("porte ouverte à {angle:.2}°, centre en {at:.3}");
    assert!((angle - 90.0).abs() < 0.5, "{angle}");
    assert!(
        (at.x + 0.45).abs() < 0.01 && (at.z + 0.45).abs() < 0.01,
        "{at}"
    );

    // Refermée, puis libérée : une caisse lancée la pousse, la butée l'arrête.
    ai.call(
        "joint_set",
        json!({ "id": door, "motor": { "position": 0 } }),
    );
    ai.seconds(3.0);
    assert!(ai.joint_at(door).abs() < 0.5);
    ai.call("joint_set", json!({ "id": door, "motor": null }));
    let pusher = ai.crate_at([0.2, 1.0, 1.0], 0.15, 20.0);
    ai.call(
        "set_component",
        json!({ "id": pusher, "name": "RigidBody3d", "value": { "velocity": [0, 1, -4] } }),
    );
    let mut most = 0f64;
    for _ in 0..60 {
        ai.seconds(0.05);
        most = most.max(ai.joint_at(door).abs());
    }
    println!(
        "poussée : ouverte jusqu'à {most:.1}°, écart {:.4} m",
        ai.worst_gap()
    );
    assert!((30.0..112.0).contains(&most), "{most}");
    assert!(ai.worst_gap() < 0.005);
}

#[test]
fn un_pont_de_corde_porte_une_caisse_et_casse_si_on_le_coupe() {
    let mut ai = Ai::new("pont");
    let bridge = ai.call(
        "mechanism_create",
        json!({ "kind": "rope_bridge", "from": [-6, 6, 0], "to": [6, 6, 0] }),
    );
    let planks: Vec<u64> = serde_json::from_value(bridge["planks"].clone()).unwrap();
    let middle = planks[planks.len() / 2];
    ai.seconds(6.0);
    let empty = ai.position(middle);
    println!(
        "{} planches, milieu à {empty:.3}, écart {:.4} m",
        planks.len(),
        ai.worst_gap()
    );
    // Le creux demandé : 6 % de 12 m.
    assert!((empty.y - (6.0 - 0.72)).abs() < 0.08, "{empty}");
    assert!(empty.z.abs() < 0.02 && ai.worst_gap() < 0.02);

    // 80 kg posés au milieu : le pont plie un peu, et porte.
    let load = ai.crate_at([0.0, 5.9, 0.0], 0.3, 80.0);
    ai.seconds(8.0);
    let (at, bent) = (ai.position(load), ai.position(middle));
    println!(
        "chargé : caisse à {at:.3}, milieu à {bent:.3}, écart {:.4} m",
        ai.worst_gap()
    );
    assert!(at.y > 4.6 && at.x.abs() < 1.5 && at.z.abs() < 0.5, "{at}");
    assert!(ai.worst_gap() < 0.03);

    // On coupe les cordes d'une planche : tout ce qui y pendait tombe.
    ai.call("joint_remove", json!({ "id": middle }));
    ai.seconds(3.0);
    let fallen = ai.position(load);
    println!("coupé : caisse à {fallen:.3}");
    assert!(fallen.y < 1.0, "{fallen}");

    // Un seul undo par action ; le dernier retire tout le pont.
    for _ in 0..3 {
        ai.call("undo", json!({}));
    }
    let left = ai.call("joint_list", json!({}));
    assert!(left["joints"].as_array().unwrap().is_empty(), "{left}");
}

#[test]
fn une_grue_leve_tourne_et_depose_une_charge() {
    let mut ai = Ai::new("grue");
    let crane = ai.call(
        "mechanism_create",
        json!({ "kind": "crane", "position": [0, 0, 0] }),
    );
    let id = |name: &str| crane[name].as_u64().unwrap();
    let (jib, trolley, hook) = (id("jib"), id("trolley"), id("hook"));
    ai.seconds(3.0);
    println!(
        "crochet à {:.3}, écart {:.4} m",
        ai.position(hook),
        ai.worst_gap()
    );

    // Descendre le crochet au-dessus d'une caisse de 300 kg et l'accrocher.
    ai.call(
        "joint_set",
        json!({ "id": hook, "motor": { "position": 6.3, "speed": 1 } }),
    );
    ai.seconds(6.0);
    let at = ai.position(hook);
    println!("crochet descendu à {at:.3}");
    let load = ai.crate_at([4.8, 0.4, 0.0], 0.4, 300.0);
    ai.seconds(1.0);
    ai.call(
        "joint_create",
        json!({ "id": load, "kind": "rope", "to": hook, "at": [4.8, 0.8, 0] }),
    );
    // Lever, tourner d'un quart de tour, avancer le chariot, tout en même temps.
    ai.call(
        "joint_set",
        json!({ "id": hook, "motor": { "position": 3, "speed": 0.5 } }),
    );
    ai.seconds(8.0);
    let lifted = ai.position(load);
    let pull = ai.joint(hook)["force"].as_f64().unwrap();
    println!("levée à {lifted:.3}, câble tendu à {pull:.0} N");
    assert!(lifted.y > 3.0, "{lifted}");
    // Charge de 300 kg et crochet de 108 kg.
    assert!((pull / (408.0 * 9.81) - 1.0).abs() < 0.1, "{pull}");
    ai.call(
        "joint_set",
        json!({ "id": jib, "motor": { "position": 90, "speed": 10 } }),
    );
    ai.call(
        "joint_set",
        json!({ "id": trolley, "motor": { "position": 7, "speed": 0.5 } }),
    );
    ai.seconds(30.0);
    let (turned, out) = (ai.joint_at(jib), ai.joint_at(trolley));
    let at = ai.position(load);
    println!(
        "flèche à {turned:.2}°, chariot à {out:.2} m, charge à {at:.3}, écart {:.4} m",
        ai.worst_gap()
    );
    assert!((turned - 90.0).abs() < 1.0 && (out - 7.0).abs() < 0.05);
    assert!(at.x.abs() < 0.6 && (at.z + 7.0).abs() < 0.6, "{at}");
    assert!(ai.worst_gap() < 0.02);

    // Déposer et décrocher : la charge reste au sol, le crochet remonte seul.
    ai.call(
        "joint_set",
        json!({ "id": hook, "motor": { "position": 6.6, "speed": 0.5 } }),
    );
    ai.seconds(9.0);
    ai.call("joint_remove", json!({ "id": load }));
    ai.call(
        "joint_set",
        json!({ "id": hook, "motor": { "position": 2, "speed": 1 } }),
    );
    ai.seconds(6.0);
    let (down, up) = (ai.position(load), ai.position(hook));
    println!("charge déposée en {down:.3}, crochet à {up:.3}");
    assert!((down.y - 0.4).abs() < 0.05 && up.y > 5.0, "{down} {up}");
}

#[test]
fn un_projectile_a_300_m_s_ne_traverse_pas_dix_centimetres() {
    let mut ai = Ai::new("projectile");
    ai.entity(json!({
        "Name": "mur", "Transform3d": { "translation": [0, 5, 0] },
        "Collider3d": { "shape": { "box": { "half_extents": [5, 5, 0.05] } } }
    }));
    let mut bullets = Vec::new();
    // Départs décalés : aucun ne doit profiter d'un hasard du calendrier.
    for i in 0..20u32 {
        let x = f64::from(i) * 0.4 - 4.0;
        bullets.push(ai.entity(json!({
            "Name": "balle",
            "Transform3d": { "translation": [x, 5.0, 20.0 + f64::from(i) * 0.37] },
            "RigidBody3d": { "velocity": [0, 0, -300] },
            "Collider3d": { "shape": { "sphere": { "radius": 0.02 } }, "density": 7800 }
        })));
    }
    ai.seconds(1.0);
    let depth = bullets
        .into_iter()
        .map(|b| ai.position(b).z)
        .fold(f32::MAX, f32::min);
    println!("balle la plus avancée : z = {depth:.3} m");
    assert!(depth > 0.0, "une balle a traversé : {depth}");
}

#[test]
fn les_erreurs_expliquent_quoi_faire() {
    let mut ai = Ai::new("erreurs_articulations");
    let id = ai.entity(json!({ "Name": "x", "Transform3d": { "translation": [0, 1, 0] } }));
    for (tool, args, word) in [
        ("joint_create", json!({ "id": id }), "hinge"),
        ("joint_create", json!({ "id": id, "kind": "gond" }), "hinge"),
        (
            "joint_create",
            json!({ "id": id, "kind": "rope", "to": 999 }),
            "999",
        ),
        (
            "joint_set",
            json!({ "id": id, "motor": { "speed": 1 } }),
            "aucune articulation",
        ),
        ("mechanism_create", json!({ "kind": "pont" }), "rope_bridge"),
        ("mechanism_create", json!({ "kind": "door" }), "position"),
        ("collider_fit", json!({ "id": id }), "Model3d"),
    ] {
        let e = ai.try_call(tool, args).unwrap_err();
        assert!(e.contains(word), "{tool} : {e}");
    }
}

#[test]
fn une_forme_epouse_son_modele() {
    let mut ai = Ai::new("forme");
    // Le cube officiel est écrit par la porte ; on s'en sert comme modèle.
    ai.call(
        "mechanism_create",
        json!({ "kind": "door", "position": [20, 0, 0] }),
    );
    let id = ai.entity(json!({
        "Name": "bloc", "Transform3d": { "translation": [0, 3, 0], "scale": [2, 1, 1] },
        "Model3d": { "model": "models/building/cube.glb" }, "RigidBody3d": {}
    }));
    let fit = ai.call("collider_fit", json!({ "id": id }));
    assert_eq!(
        (fit["shape"].as_str(), fit["count"].as_u64()),
        (Some("convex"), Some(8)),
        "{fit}"
    );
    ai.seconds(3.0);
    let at = ai.position(id);
    assert!((at.y - 0.5).abs() < 0.02, "{at}");
}

/// Phase 117 : charge mesurée et budget réglé par MCP.
#[test]
fn physics_load_and_budget_through_mcp() {
    let mut ai = Ai::new("charge");
    let load = ai.call(
        "physics_load",
        json!({ "bodies": 900, "active": 400, "threads": 2 }),
    );
    assert_eq!(load["identical"], true, "{load}");
    assert_eq!(load["many_threads"]["threads_used"], 2, "{load}");
    let error = ai
        .try_call("physics_load", json!({ "bodies": 10, "active": 20 }))
        .unwrap_err();
    assert!(error.contains("dépasse « bodies »"), "{error}");

    ai.entity(json!({ "Name": "budget", "PhysicsBudget": { "full_detail_bodies": 2 } }));
    for i in 0..5 {
        ai.entity(json!({
            "Transform3d": { "translation": [i * 3, 20, 0] },
            "RigidBody3d": { "kind": "dynamic" },
            "Collider3d": { "shape": { "sphere": { "radius": 0.5 } } }
        }));
    }
    for _ in 0..3 {
        ai.game.tick();
    }
    let world = ai.call("physics_world", json!({}));
    assert_eq!(world["reduced"], true, "{world}");
    assert_eq!(world["substeps_per_tick"], 1, "{world}");
}
