//! Longues parties : gaz, chaleur et électricité tournent des minutes de jeu sans dérive, sans
//! valeur impossible et sans objets qui s'accumulent.
//!
//! `SE_LONGUE_TICKS=72000` joue une heure ; `SE_LONGUE_BAVARD=1` affiche les mesures.

#![allow(clippy::unwrap_used)]

mod commun;

use commun::Bench;
use se_ecs::prelude::Without;
use se_ecs::resource::IsResource;
use se_mcp::ToolContent;
use serde_json::{Value, json};

fn ask(b: &mut Bench, tool: &str, args: Value) -> Value {
    match &b.tool(tool, args)[0] {
        ToolContent::Json(value) => value.clone(),
        ToolContent::Text(text) => serde_json::from_str(text).unwrap_or(json!(text)),
        ToolContent::Png(_) => Value::Null,
    }
}

fn make(b: &mut Bench, tool: &str, args: Value) -> u64 {
    let made = ask(b, tool, args);
    made["id"]
        .as_u64()
        .unwrap_or_else(|| panic!("{tool} sans id : {made}"))
}

fn block(
    b: &mut Bench,
    name: &str,
    matter: &str,
    at: [f32; 3],
    size: [f32; 3],
    fixed: bool,
) -> u64 {
    let id = make(
        b,
        "create_entity",
        json!({ "components": {
            "Name": name,
            "Transform3d": { "translation": at, "scale": size },
            "RigidBody3d": { "kind": if fixed { "fixed" } else { "dynamic" } },
            "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } }
        } }),
    );
    b.tool("matter_apply", json!({ "id": id, "material": matter }));
    id
}

/// Atelier : réservoirs, pompe, fuite, chauffage, feu dans une pièce, circuit et batterie.
fn workshop() -> Bench {
    let mut b = Bench::new("collecte-3d");
    let b_ = &mut b;
    let tank = make(
        b_,
        "gas_volume",
        json!({ "name": "réservoir", "kind": "tank", "position": [20, 1, 0] }),
    );
    let room = make(
        b_,
        "gas_volume",
        json!({ "name": "salle", "kind": "room", "position": [24, 1.5, 0], "size": [4, 3, 4] }),
    );
    make(
        b_,
        "gas_link",
        json!({ "from": tank, "to": room, "diameter": 0.004 }),
    );
    make(b_, "gas_link", json!({ "from": room, "diameter": 0.05 }));
    make(
        b_,
        "gas_link",
        json!({ "from": room, "to": tank, "pump": { "flow": 100, "max_pressure": 9, "on": true } }),
    );
    let hot = make(
        b_,
        "gas_volume",
        json!({ "name": "chaudière", "kind": "tank", "position": [30, 1, 0], "heating": 300, "breakable": false }),
    );
    let cold = make(
        b_,
        "gas_volume",
        json!({ "name": "propane", "kind": "tank", "position": [32, 1, 0], "gas": "propane", "mass": 5 }),
    );
    make(b_, "gas_link", json!({ "from": cold, "diameter": 0.001 }));
    make(
        b_,
        "gas_volume",
        json!({ "name": "ballon", "kind": "balloon", "position": [35, 3, 0] }),
    );
    make(
        b_,
        "gas_piston",
        json!({ "position": [38, 0.5, 0], "chamber": hot }),
    );
    let air = make(b_, "heat_room", json!({ "position": [50, 0, 0] }));
    let log = block(
        b_,
        "bûche",
        "chêne",
        [50.0, 0.5, 0.0],
        [0.4, 0.4, 0.4],
        true,
    );
    let beam = block(
        b_,
        "poutre",
        "acier",
        [50.0, 1.6, 0.0],
        [1.0, 0.1, 0.1],
        true,
    );
    let crate_ = block(
        b_,
        "caisse",
        "sapin",
        [50.0, 0.4, 1.0],
        [0.6, 0.6, 0.6],
        false,
    );
    b_.tool("heat_object", json!({ "id": log, "ignite": true }));
    let _ = (air, beam, crate_);
    let ice = block(
        b_,
        "barre",
        "aluminium",
        [60.0, 0.5, 0.0],
        [0.3, 0.3, 0.3],
        true,
    );
    b_.tool("heat_object", json!({ "id": ice, "watts": 500 }));
    let grid = make(
        b_,
        "electric_device",
        json!({ "kind": "generator", "position": [70, 1, 0] }),
    );
    let mut before = grid;
    for i in 0..6 {
        let kind = ["breaker", "lamp", "heater", "motor", "appliance", "socket"][i];
        let d = make(
            b_,
            "electric_device",
            json!({ "kind": kind, "position": [71.0 + i as f32, 1.0, 0.0] }),
        );
        make(b_, "electric_cable", json!({ "from": before, "to": d }));
        if i == 0 {
            before = d;
        }
    }
    let battery = make(
        b_,
        "electric_device",
        json!({ "kind": "battery", "watt_hours": 20, "position": [80, 1, 0] }),
    );
    let lamp = make(
        b_,
        "electric_device",
        json!({ "kind": "lamp", "volts": 12, "watts": 60, "lamp": "filament", "position": [82, 1, 0] }),
    );
    make(b_, "electric_cable", json!({ "from": battery, "to": lamp }));
    b
}

/// Valeurs absentes (`null`) d'une scène : un nombre qui n'est plus fini s'écrit ainsi.
fn nulls(v: &Value, path: String, out: &mut Vec<String>) {
    match v {
        Value::Null => out.push(path),
        Value::Array(a) => a
            .iter()
            .enumerate()
            .for_each(|(i, v)| nulls(v, format!("{path}/{i}"), out)),
        Value::Object(o) => o
            .iter()
            .for_each(|(k, v)| nulls(v, format!("{path}/{k}"), out)),
        _ => {}
    }
}

fn scene(b: &mut Bench) -> Value {
    let engine = &mut b.state.engine;
    let text = se_core::scene_to_string(&mut engine.world, &engine.registry).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// Entités vivantes, objets internes compris. Une ressource est aussi une entité pour l'ECS : celles
/// que les systèmes créent à leur premier passage ne sont pas des objets.
fn alive(b: &mut Bench) -> usize {
    let world = &mut b.state.engine.world;
    let mut objects = world.query_filtered::<(), Without<IsResource>>();
    objects.iter(world).count()
}

#[test]
fn a_workshop_runs_for_a_long_time() {
    let ticks: u64 = std::env::var("SE_LONGUE_TICKS")
        .ok()
        .and_then(|t| t.parse().ok())
        .unwrap_or(2_400);
    let talk = std::env::var_os("SE_LONGUE_BAVARD").is_some();
    let mut b = workshop();
    let mut empty = Vec::new();
    nulls(&scene(&mut b), String::new(), &mut empty);
    b.state.play();
    let start = alive(&mut b);
    let step = ticks / 10;
    for part in 0..10 {
        let t = std::time::Instant::now();
        for _ in 0..step {
            b.state.engine.tick();
        }
        let spent = t.elapsed();
        let faults = b.state.engine.take_new_faults();
        assert!(faults.is_empty(), "{faults:?}");
        let s = scene(&mut b);
        let mut now = Vec::new();
        nulls(&s, String::new(), &mut now);
        now.retain(|p| !empty.contains(p));
        assert!(now.is_empty(), "valeurs impossibles : {now:?}");
        let alive = alive(&mut b);
        assert!(
            alive <= start + 20,
            "les objets s'accumulent : {start} → {alive}"
        );
        if talk {
            println!(
                "== {part} {:?}/tick, {} entités, {} octets, nulls {now:?}",
                spent / step as u32,
                alive,
                s.to_string().len()
            );
            for tool in ["gas_state", "heat_state", "electric_state"] {
                println!("{tool} {}", ask(&mut b, tool, json!({})));
            }
            println!(
                "{}",
                std::fs::read_to_string("/proc/self/status")
                    .unwrap()
                    .lines()
                    .find(|l| l.starts_with("VmRSS"))
                    .unwrap()
            );
        }
    }
}
