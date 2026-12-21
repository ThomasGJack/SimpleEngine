//! Validation phase 54 : 10 000 PNJ simulés à 20 Hz (7 000 villageois en utility AI avec
//! routine de sommeil, 2 000 gardes en arbre de comportement, 1 000 marchands en GOAP) sur
//! 2 km × 2 km, 20 joueurs qui rapprochent les PNJ voisins du niveau de détail 0, et le
//! directeur IA qui déclenche des évènements. Trois minutes de jeu (jour de 20 min) : de 20 h à 23 h 36, le coucher des villageois (22 h)
//! est dedans.
//!
//! `SE_NPC_TICKS` (défaut 3 600), `SE_NPC_REPORT=fichier.json` (capture d'écran).

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::Instant;

use se_core::Engine;
use se_gameplay::{GameplayConfig, GameplayRegistry, Npc, NpcStats, Rng, call_direct, install};
use serde_json::{Value, json};

const NPCS: [(&str, u64); 3] = [("villageois", 7000), ("garde", 2000), ("marchand", 1000)];

fn data_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/resources")
}

fn call(engine: &mut Engine, name: &str, args: Value) -> Value {
    let registry = engine.world.resource::<GameplayRegistry>().0.clone();
    call_direct(&mut engine.world, &registry, name, &args)
        .unwrap_or_else(|e| panic!("{name} {args} : {e}"))
}

#[test]
fn dix_mille_pnj_a_20_hz() {
    let mut engine = Engine::new(20.0).unwrap();
    let errors = install(&mut engine, GameplayConfig::new(data_root())).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let mut rng = Rng::new(54);
    let mut pos = || {
        [
            (rng.unit() * 2000.0 - 1000.0) as f32,
            (rng.unit() * 2000.0 - 1000.0) as f32,
        ]
    };
    for (tag, n) in [
        ("maison", 200),
        ("taverne", 60),
        ("champ", 80),
        ("place", 40),
        ("rempart", 60),
        ("caserne", 20),
        ("entrepot", 20),
        ("marche", 20),
    ] {
        for _ in 0..n {
            let [x, y] = pos();
            call(
                &mut engine,
                "npc.place",
                json!({ "tag": tag, "x": x, "y": y }),
            );
        }
    }
    for (brain, n) in NPCS {
        call(
            &mut engine,
            "npc.spawn_many",
            json!({ "brain": brain, "count": n, "radius": 1000.0 }),
        );
    }
    let mut players = Vec::new();
    for i in 0..20 {
        let [x, y] = pos();
        let (out, _) = se_command::Command::CreateEntity {
            id: None,
            components: [
                ("Name".to_owned(), json!(format!("joueur_{i}"))),
                ("Transform".to_owned(), json!({ "translation": [x, y] })),
            ]
            .into_iter()
            .collect(),
            scene_order: None,
        }
        .apply(&mut engine.world, &engine.registry)
        .unwrap();
        let id = out.entity.unwrap();
        call(&mut engine, "npc.observe", json!({ "entity": id.0 }));
        players.push(id);
    }
    call(&mut engine, "survival.set_time", json!({ "hour": 20.0 }));
    // Un PNJ conversationnel : la mémoire alimente le prompt du LLM externe.
    let npcs: Vec<u64> = {
        let mut q = engine.world.query::<(&se_command::EntityId, &Npc)>();
        q.iter(&engine.world).map(|(id, _)| id.0).collect()
    };
    assert_eq!(npcs.len(), 10_000);
    let smith = npcs[0];
    call(
        &mut engine,
        "npc.remember",
        json!({ "npc": smith, "text": "Le pont du nord s'est effondré hier", "importance": 9 }),
    );
    call(
        &mut engine,
        "npc.remember",
        json!({ "npc": smith, "text": "J'aime la soupe aux choux", "importance": 2 }),
    );
    let talk = call(
        &mut engine,
        "npc.talk",
        json!({ "npc": smith, "speaker": "Ana", "text": "Comment aller au pont du nord ?" }),
    );
    let prompt = talk["prompt"].as_str().unwrap();
    assert!(prompt.contains("pont du nord s'est effondré"), "{prompt}");
    call(
        &mut engine,
        "npc.say",
        json!({ "npc": smith, "text": "Le pont est tombé, passe par le gué." }),
    );

    let ticks: u64 = std::env::var("SE_NPC_TICKS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3600);
    let mut curve = Vec::new();
    let mut worst = 0.0f64;
    let begin = Instant::now();
    let mut done = 0;
    while done < ticks {
        let t0 = Instant::now();
        engine.run_ticks(100);
        let ms = t0.elapsed().as_secs_f64() * 1000.0 / 100.0;
        worst = worst.max(ms);
        done += 100;
        let s = engine.world.resource::<NpcStats>().clone();
        let sleeping = {
            let mut q = engine.world.query::<&Npc>();
            q.iter(&engine.world)
                .filter(|n| n.action.as_deref() == Some("dormir"))
                .count()
        };
        curve.push(json!({ "t": done as f32 / 20.0, "ms": ms, "lod": s.lod, "thinks": s.thinks, "sleeping": sleeping, "done": s.done_by_brain }));
    }
    let avg = begin.elapsed().as_secs_f64() * 1000.0 / ticks as f64;
    let stats = engine.world.resource::<NpcStats>().clone();
    let dir = call(&mut engine, "director.status", json!({}));
    let last = curve.last().unwrap().clone();
    println!("{avg:.2} ms/tick en moyenne (pire {worst:.2}) · {stats:?}\ndirecteur {dir}\n{last}");
    if let Ok(path) = std::env::var("SE_NPC_REPORT") {
        let out = json!({ "avg_ms": avg, "worst_ms": worst, "curve": curve, "stats": stats, "director": dir, "release": !cfg!(debug_assertions) });
        std::fs::write(path, serde_json::to_string_pretty(&out).unwrap()).unwrap();
    }
    // 20 Hz = 50 ms par tick. En debug (non optimisé), on tolère 4 fois plus.
    let budget = if cfg!(debug_assertions) { 200.0 } else { 50.0 };
    assert!(avg < budget, "{avg:.1} ms/tick > {budget} ms");
    assert_eq!(stats.npcs, 10_000);
    assert!(
        stats.lod[0] > 0 && stats.lod[2] > stats.lod[0],
        "LOD {:?}",
        stats.lod
    );
    for (brain, _) in NPCS {
        assert!(
            stats.done_by_brain.get(brain).copied().unwrap_or(0) > 100,
            "{brain} inactif : {stats:?}"
        );
    }
    // Routine : après 22 h, la plupart des villageois vont dormir.
    assert!(last["sleeping"].as_u64().unwrap() > 3500, "{last}");
    // GOAP : les marchands vendent après s'être réapprovisionnés.
    for (action, min) in [
        ("reapprovisionner", 100),
        ("vendre", 0),
        ("manger", 100),
        ("poursuivre", 0),
    ] {
        assert!(
            stats.done_by_action.get(action).copied().unwrap_or(0) > min,
            "{action} : {stats:?}"
        );
    }
    // Directeur : au moins un évènement, et les gardes ont réagi.
    assert!(dir["fired"].as_u64().unwrap() >= 1, "{dir}");
    assert!(
        stats.done_by_action.get("poursuivre").copied().unwrap_or(0) > 0,
        "{stats:?}"
    );
}
