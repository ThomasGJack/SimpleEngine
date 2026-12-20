//! Validation phase 52 : 50 personnages autonomes avec besoins, humeurs et relations vivent
//! une semaine de jeu (7 jours de 20 min = 168 000 ticks à 20 Hz) dans un quartier de
//! 10 maisons (lits, cuisines, douches, télés), sans aucune intervention.
//!
//! `SE_LIFE_TICKS`, `SE_LIFE_REPORT=fichier.json` (capture d'écran).

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::Instant;

use se_command::{Command, EntityId};
use se_core::Engine;
use se_gameplay::{
    GameEvents, GameplayConfig, GameplayRegistry, Mood, Needs, Relationships, call_direct,
    find_entity, install,
};
use serde_json::{Value, json};

const PEOPLE: usize = 50;
const HOUSES: usize = 10;
const DAY_TICKS: u64 = 24_000;

fn data_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/resources")
}

fn create(engine: &mut Engine, components: Value) -> EntityId {
    let Value::Object(map) = components else {
        panic!("objet attendu")
    };
    let (out, _) = Command::CreateEntity {
        id: None,
        components: map.into_iter().collect(),
        scene_order: None,
    }
    .apply(&mut engine.world, &engine.registry)
    .unwrap();
    out.entity.unwrap()
}

fn call(engine: &mut Engine, name: &str, args: Value) -> Value {
    let registry = engine.world.resource::<GameplayRegistry>().0.clone();
    call_direct(&mut engine.world, &registry, name, &args)
        .unwrap_or_else(|e| panic!("{name} {args} : {e}"))
}

#[derive(Default, Debug, serde::Serialize)]
struct Snapshot {
    day: u64,
    mood_avg: f32,
    mood_min: f32,
    needs_avg: f32,
    friends: usize,
    couples: usize,
    /// Brouilles (amitié négative).
    enemies: usize,
}

fn snapshot(engine: &mut Engine, people: &[EntityId], day: u64) -> Snapshot {
    let mut s = Snapshot {
        day,
        mood_min: 100.0,
        ..Snapshot::default()
    };
    let w = &mut engine.world;
    for p in people {
        let e = find_entity(w, *p).unwrap();
        let mood = w.get::<Mood>(e).unwrap().value;
        let needs = w.get::<Needs>(e).unwrap();
        s.mood_avg += mood / people.len() as f32;
        s.mood_min = s.mood_min.min(mood);
        s.needs_avg += needs.values.values().sum::<f32>() / 5.0 / people.len() as f32;
        for r in w.get::<Relationships>(e).unwrap().with.values() {
            if r.friendship >= 50.0 {
                s.friends += 1;
            }
            if r.romance >= 50.0 {
                s.couples += 1;
            }
            if r.friendship < 0.0 {
                s.enemies += 1;
            }
        }
    }
    // Chaque lien est compté des deux côtés.
    s.friends /= 2;
    s.couples /= 2;
    s.enemies /= 2;
    s
}

#[test]
fn cinquante_personnages_vivent_une_semaine() {
    let mut engine = Engine::new(20.0).unwrap();
    let errors = install(&mut engine, GameplayConfig::new(data_root())).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    for h in 0..HOUSES {
        for (kind, acts, cap) in [
            ("lit", json!(["dormir"]), 3),
            ("cuisine", json!(["cuisiner"]), 2),
            ("douche", json!(["douche"]), 1),
            ("tele", json!(["regarder_tv"]), 3),
        ] {
            let id = create(&mut engine, json!({ "Name": format!("{kind}_{h}") }));
            call(
                &mut engine,
                "life.make_object",
                json!({ "entity": id.0, "activities": acts, "capacity": cap }),
            );
        }
    }
    let mut people = Vec::new();
    for i in 0..PEOPLE {
        let id = create(&mut engine, json!({ "Name": format!("habitant_{i}") }));
        call(&mut engine, "life.spawn", json!({ "entity": id.0 }));
        people.push(id);
    }
    let ticks: u64 = std::env::var("SE_LIFE_TICKS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(7 * DAY_TICKS + 100);
    let begin = Instant::now();
    let mut days = Vec::new();
    let mut done = 0;
    while done < ticks {
        let step = DAY_TICKS.min(ticks - done).max(1);
        engine.run_ticks(step);
        done += step;
        if step == DAY_TICKS {
            days.push(snapshot(&mut engine, &people, done / DAY_TICKS));
        }
    }
    let ms = begin.elapsed().as_secs_f64() * 1000.0 / ticks as f64;
    // Activités et interactions de la semaine (évènements gardés : les 4096 derniers seulement,
    // donc on compte sur les relations et les besoins plutôt que sur l'historique complet).
    let events = engine.world.resource::<GameEvents>();
    let recent: Vec<String> = events.since(0).map(|e| e.kind.clone()).collect();
    let time = call(&mut engine, "survival.time", json!({}));
    let mut neglect_max = 0.0f32;
    let mut related_min = usize::MAX;
    for p in &people {
        let e = find_entity(&mut engine.world, *p).unwrap();
        neglect_max = neglect_max.max(engine.world.get::<Needs>(e).unwrap().neglect);
        related_min = related_min.min(engine.world.get::<Relationships>(e).unwrap().with.len());
    }
    let last = days.last().unwrap();
    println!(
        "{:#?}\n{ms:.2} ms/tick · négligence max {neglect_max:.0} s · relations min {related_min} · jour {time}",
        days
    );
    if let Ok(path) = std::env::var("SE_LIFE_REPORT") {
        let out = json!({ "days": days, "ms_per_tick": ms, "neglect_max": neglect_max, "related_min": related_min });
        std::fs::write(path, serde_json::to_string_pretty(&out).unwrap()).unwrap();
    }
    if ticks >= 7 * DAY_TICKS {
        assert_eq!(time["day"], 7, "une semaine écoulée");
    }
    // Ils vivent bien : humeur moyenne positive, aucun besoin laissé à 0 plus d'une heure de jeu.
    assert!(last.mood_avg > 20.0, "{last:?}");
    assert!(
        // 50 s de jeu = 1 heure de jeu (jour de 20 min).
        neglect_max < 50.0,
        "un besoin est resté à 0 trop longtemps : {neglect_max} s"
    );
    // Ils se lient : chacun connaît du monde, des amitiés, des couples et quelques brouilles.
    assert!(related_min >= 5, "relations min {related_min}");
    assert!(
        last.friends >= 15 && last.couples >= 3 && last.enemies >= 1,
        "{last:?}"
    );
    assert!(
        recent.iter().any(|k| k == "interaction") && recent.iter().any(|k| k == "activity_done")
    );
}
