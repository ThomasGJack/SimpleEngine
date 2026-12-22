//! Critère de la phase 160, entièrement par MCP : un immeuble de 5 étages perd deux poteaux
//! devant 10 vrais clients. Seule la partie portée tombe, tous voient le même effondrement sous
//! 20 Ko/s, et la ruine est la même après un redémarrage du serveur.
//!
//! `cargo test -p server --test effondrement -- --nocapture`

#![allow(clippy::unwrap_used)]

#[path = "common/ruins.rs"]
mod ruins;

use std::collections::{BTreeMap, HashSet};

use ruins::{LIMIT, Screen, Seen, Table, gap, live, ruins, seen};
use se_command::EntityId;
use se_net::ClientState;
use se_persist::MemoryWorldStore;
use serde_json::json;

const PLAYERS: usize = 10;

#[test]
fn un_immeuble_perd_deux_poteaux_devant_10_joueurs_et_reste_en_ruine() {
    let store = MemoryWorldStore::new();
    let mut table = Table::new(&store);
    let port = table.game.net.local_addr().unwrap().port();
    let mut screens: Vec<Screen> = (0..PLAYERS).map(|i| Screen::new(port, i)).collect();
    let made = table.call(
        "structure_object",
        json!({ "kind": "building", "position": [0, 0, -14] }),
    );
    let parts: BTreeMap<EntityId, String> = made["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            let id = serde_json::from_value(p["id"].clone()).unwrap();
            (id, p["name"].as_str().unwrap().to_owned())
        })
        .collect();
    live(&mut table, &mut screens, 6.0);
    assert!(
        screens
            .iter()
            .all(|s| *s.net.state() == ClientState::Connected),
        "tous les clients ne sont pas entrés"
    );
    let state = table.call("structure_state", json!({}));
    assert_eq!(state["fallen"], json!([]));
    assert_eq!(state["broken"], json!([]));

    for (id, name) in &parts {
        if name.ends_with("poteau A1 étage 0") || name.ends_with("poteau A2 étage 0") {
            table.call("delete_entity", json!({ "id": id, "confirm": true }));
        }
    }
    let mut peak = 0;
    let mut struck = HashSet::new();
    for second in 1..=16 {
        let rate = live(&mut table, &mut screens, 1.0);
        println!("seconde {second} : {:.1} Ko/s", rate as f32 / 1024.0);
        peak = peak.max(rate);
        let state = table.call("structure_state", json!({}));
        for b in state["breaks"].as_array().unwrap() {
            if b["cause"] == "impact" {
                struck.insert(serde_json::from_value::<EntityId>(b["id"].clone()).unwrap());
            }
        }
    }
    println!("débit au plus fort : {:.1} Ko/s", peak as f32 / 1024.0);

    // Seule tombe la partie que portaient les deux poteaux : la travée A. Un chaînage voisin,
    // qui ne porte rien, peut casser sous une dalle qui lui tombe dessus.
    let mut bystanders = 0;
    let truth = ruins(&mut table);
    let down = |s: &Seen| {
        let count = s.rubble.as_ref().map_or(1, |r| usize::from(r.pieces));
        s.fallen || s.shards.loose.len() + s.shards.gone.len() > count / 2
    };
    for (id, name) in &parts {
        let mut words = name.split(' ').skip(1);
        let (what, at) = (words.next().unwrap(), words.next().unwrap());
        let carried = match what {
            "poteau" | "poutre" => at == "A1" || at == "A2",
            _ => at.starts_with('A'),
        };
        let fell = truth.get(id).is_none_or(|(_, s)| down(s));
        if fell && !carried && what == "chaînage" && struck.contains(id) {
            bystanders += 1;
            continue;
        }
        assert_eq!(fell, carried, "{name}");
    }

    assert!(bystanders <= 2, "{bystanders} voisins cassés");

    // Les 10 joueurs voient la même ruine.
    let (mut worst, mut shards) = (0.0_f32, 0);
    for s in &screens {
        for (id, (net, there)) in &truth {
            let entity = s.net.mirror_entity(net.0).unwrap();
            let here = seen(&s.engine.world, entity);
            worst = worst.max(gap(&parts[id], there, &here));
            shards += here.shards.loose.len();
        }
    }
    println!("{shards} morceaux vus, écart le plus grand {worst:.4} m");
    assert!(worst < 0.15, "{worst} m");
    assert!(peak < LIMIT, "{peak} octets/s");

    // Arrêt, puis nouveau départ sur la même base.
    drop(screens);
    let written = table.game.save_world().unwrap();
    table.game.net.shutdown();
    drop(table);
    println!(
        "{written} objets au dernier lot, {} en base",
        store.snapshot().len()
    );
    let mut table = Table::new(&store);
    assert_eq!(table.game.building.ruins, truth.len());
    let mut worst = [0.0_f32; 2];
    for (step, worst) in worst.iter_mut().enumerate() {
        // Au premier tick, puis 5 s plus tard.
        for _ in 0..(100 * step).max(1) {
            table.game.tick();
        }
        let after = ruins(&mut table);
        assert_eq!(after.len(), truth.len(), "des éléments ont disparu");
        for (id, (_, before)) in &truth {
            let (_, now) = &after[id];
            assert_eq!(before.fallen, now.fallen, "{}", parts[id]);
            *worst = worst.max(gap(&parts[id], before, now));
        }
    }
    println!(
        "après redémarrage : écart le plus grand {:.4} m, {:.4} m après 5 s",
        worst[0], worst[1]
    );
    assert!(worst[0] < 0.02, "{} m", worst[0]);
    // Les quelques morceaux qui bougeaient encore à l'arrêt finissent de se poser.
    assert!(worst[1] < 0.2, "{} m", worst[1]);
}
