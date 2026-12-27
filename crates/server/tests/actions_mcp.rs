//! Critère de la phase 141 refait par une IA, uniquement par MCP : poser une porte et un objet,
//! agir, viser une partie du corps, puis mesurer à 150 ms de latence ce que voit un joueur.

#![allow(clippy::unwrap_used)]

mod common;

use std::thread;
use std::time::Duration;

use common::{Ai, with_ai};
use serde_json::{Value, json};

fn count(ai: &mut Ai) -> u64 {
    ai.call("list_players", json!({}))["total"]
        .as_u64()
        .unwrap()
}

/// L'ordinateur s'est figé pendant l'essai : une image du joueur témoin, ou une réponse du serveur
/// (la latence simulée est constante), a pris bien plus de temps que les autres.
fn machine_froze(report: &Value) -> bool {
    let mut answers: Vec<f64> = report["gestures"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|g| g["confirmed_ms"].as_f64())
        .collect();
    answers.sort_by(f64::total_cmp);
    let late = answers.last().unwrap_or(&0.0) - answers.get(answers.len() / 2).unwrap_or(&0.0);
    report["longest_frame_ms"].as_f64().unwrap() > 80.0 || late > 100.0
}

#[test]
fn at_150_ms_a_door_and_a_shot_react_on_the_next_frame() {
    let game = with_ai(|ai| {
        let mut report = ai.call("action_probe", json!({}));
        println!("{report:#}");
        // Juste après un gel, le joueur ne voit plus ce que le serveur juge, le temps d'un tir.
        for _ in 0..2 {
            if report["passed"] == true || !machine_froze(&report) {
                break;
            }
            println!("ordinateur figé pendant l'essai : il est refait");
            report = ai.call("action_probe", json!({}));
            println!("{report:#}");
        }
        assert_eq!(report["passed"], true, "{report:#}");
        assert_eq!(report["latency_ms"], 150.0);
        assert_eq!(report["worst_frames"], 1);
        let gestures = report["gestures"].as_array().unwrap();
        assert_eq!(gestures.len(), 10, "2 portes, 8 tirs");
        for g in gestures {
            // La confirmation, elle, a fait l'aller-retour.
            assert!(g["confirmed_ms"].as_f64().unwrap() > 145.0, "{g}");
        }
        for part in ["head", "torso", "arms", "legs"] {
            assert!(gestures.iter().any(|g| g["judged"] == part), "{part}");
        }
        // Le joueur témoin est reparti et l'anti-triche n'a rien relevé.
        thread::sleep(Duration::from_millis(500));
        assert_eq!(count(ai), 0);
        assert_eq!(ai.call("action_stats", json!({}))["stats"]["suspicious"], 0);
    });
    assert!(game.admin.guard.detections(None).is_empty());
    assert!(game.probe.is_none());
}

#[test]
fn an_ai_places_and_tries_a_door_an_item_and_a_shot() {
    let game = with_ai(|ai| {
        ai.call(
            "data_define_item",
            json!({"file": "essai/data/items.json", "item": {"id": "pain", "name": "Pain"}}),
        );
        ai.call("spawn_bots", json!({"n": 1}));
        let bot = ai.call("list_players", json!({}))["players"][0].clone();
        let id = bot["id"].as_u64().unwrap();
        let entity = bot["entity_id"].as_u64().unwrap();
        // Le bot reste sur place.
        ai.call_text("bot_goto", json!({"id": id, "target": bot["position"]}));
        thread::sleep(Duration::from_millis(1500));
        let body = ai.call("combat_body", json!({"id": id}));
        let legs = center(&body, "legs");
        let at = |dx: f64, dz: f64| json!([legs[0] + dx, 0.0, legs[2] + dz]);

        let door = ai.call("nav_door_add", json!({"position": at(0.0, -1.2)}));
        let bread = ai.call(
            "action_object_add",
            json!({"position": at(0.8, 0.0), "item": "pain", "count": 3}),
        );
        let crate_ = ai.call(
            "action_object_add",
            json!({"position": at(-0.8, 0.0), "kind": "carry"}),
        );
        let unknown = ai.call_error(
            "action_object_add",
            json!({"position": at(0.8, 0.0), "item": "epee"}),
        );
        assert!(unknown.contains("pain"), "{unknown}");

        let act = |ai: &mut Ai, action: &str, target: &Value| {
            ai.call(
                "action_perform",
                json!({"player": id, "action": action, "target": target["id"]}),
            )
        };
        for (action, target) in [("open", &door), ("take", &bread), ("grab", &crate_)] {
            let done = act(ai, action, target);
            assert_eq!(done["accepted"], true, "{action} : {done}");
        }
        thread::sleep(Duration::from_millis(1200));
        let opened = ai.call(
            "get_component",
            json!({"id": door["id"], "name": "NavDoor"}),
        );
        assert_eq!(opened["open"], 1.0, "{opened}");
        let owner = ai.call("get_component", json!({"id": entity, "name": "Inventory"}));
        let owner = owner.to_string();
        assert!(owner.contains("pain"), "{owner}");
        assert!(
            ai.call("action_perform", json!({"player": id, "action": "drop"}))["accepted"] == true
        );

        // Verrouillée ou trop loin : refus expliqué.
        ai.call(
            "nav_door_set",
            json!({"id": door["id"], "open": false, "locked": true}),
        );
        let locked = act(ai, "open", &door);
        assert!(locked["reason"].as_str().unwrap().contains("verrouillée"));
        let far = ai.call("nav_door_add", json!({"position": at(30.0, 0.0)}));
        let far = act(ai, "open", &far);
        assert!(far["reason"].as_str().unwrap().contains("hors de portée"));
        let stats = ai.call("action_stats", json!({}));
        assert_eq!(stats["stats"]["accepted"], 4, "{stats}");
        assert_eq!(stats["stats"]["refused"], 2, "{stats}");

        // Un tireur vise la tête puis les jambes : les dégâts suivent la partie touchée.
        ai.call("spawn_bots", json!({"n": 1}));
        let players = ai.call("list_players", json!({}));
        let shooter = players["players"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] != id)
            .unwrap()
            .clone();
        let place = json!({"translation": at(0.0, 5.0)});
        ai.call(
            "set_component",
            json!({"id": shooter["entity_id"], "name": "Transform3d", "value": place}),
        );
        thread::sleep(Duration::from_millis(400));
        let mut damage = Vec::new();
        for part in ["head", "legs"] {
            let body = ai.call("combat_body", json!({"id": id, "rewind_ms": 150}));
            let shot = ai.call(
                "combat_fire",
                json!({"shooter": shooter["id"], "aim": center(&body, part), "rewind_ms": 150}),
            );
            assert_eq!(shot["part"], part, "{shot}");
            damage.push(shot["damage"].as_f64().unwrap());
            thread::sleep(Duration::from_millis(400));
        }
        assert!(damage[0] > 2.0 * damage[1], "{damage:?}");
    });
    drop(game);
}

/// Milieu de la première capsule de `part`.
fn center(body: &Value, part: &str) -> [f64; 3] {
    let zones = body["zones"].as_array().unwrap();
    let zone = zones.iter().find(|z| z["part"] == part).unwrap();
    serde_json::from_value(zone["center"].clone()).unwrap()
}
