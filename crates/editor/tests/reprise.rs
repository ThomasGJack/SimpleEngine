//! Une partie enregistrée puis rechargée est la même partie : chaque scène du dépôt tourne
//! deux secondes, est enregistrée, rechargée dans un moteur neuf et réenregistrée. Les deux
//! fichiers doivent dire la même chose, composant par composant.
//!
//! `SE_REPRISE_SCENE=<partie du nom>` limite à une scène, `SE_REPRISE_TICKS=400` la joue plus
//! longtemps.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use editor::state::EditorState;
use serde_json::{Value, json};

fn scenes(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            scenes(&path, out);
        } else if path.extension().is_some_and(|e| e == "sescene") {
            out.push(path);
        }
    }
}

/// Dossier `assets` dont dépend une scène.
fn assets_of(scene: &Path) -> &Path {
    scene
        .ancestors()
        .find(|p| p.file_name().is_some_and(|n| n == "assets"))
        .unwrap_or_else(|| scene.parent().unwrap())
}

fn save(state: &mut EditorState) -> Value {
    let engine = &mut state.engine;
    let text = se_core::scene_to_string(&mut engine.world, &engine.registry).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// Premier écart entre `a` et `b`, avec son chemin. `tolerance` : écart relatif admis entre deux
/// nombres.
fn difference(a: &Value, b: &Value, path: &str, tolerance: f64) -> Option<String> {
    let close = |x: Option<f64>, y: Option<f64>| match (x, y) {
        (Some(x), Some(y)) => (x - y).abs() <= tolerance * x.abs().max(1.0),
        _ => false,
    };
    match (a, b) {
        (Value::Number(x), Value::Number(y)) if close(x.as_f64(), y.as_f64()) => None,
        (Value::Object(x), Value::Object(y)) => {
            let keys: std::collections::BTreeSet<_> = x.keys().chain(y.keys()).collect();
            keys.into_iter().find_map(|k| match (x.get(k), y.get(k)) {
                (Some(p), Some(q)) => difference(p, q, &format!("{path}/{k}"), tolerance),
                (Some(p), None) => Some(format!("{path}/{k} perdu ({p:.80})")),
                (None, Some(q)) => Some(format!("{path}/{k} apparu ({q:.80})")),
                (None, None) => None,
            })
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => x
            .iter()
            .zip(y)
            .enumerate()
            .find_map(|(i, (p, q))| difference(p, q, &format!("{path}/{i}"), tolerance)),
        _ if a == b => None,
        _ => Some(format!("{path} : {a} → {b}")),
    }
}

fn compare(
    before: &Value,
    after: &Value,
    tolerance: f64,
    name: &str,
    problems: &mut BTreeMap<String, String>,
) {
    let list = |v: &Value| v["entities"].as_array().unwrap().clone();
    let (a, b) = (list(before), list(after));
    if a.len() != b.len() {
        problems.insert(
            format!("{name} (nombre d'entités)"),
            format!("{} → {}", a.len(), b.len()),
        );
        return;
    }
    for (x, y) in a.iter().zip(&b) {
        let names = |v: &Value| -> Vec<String> {
            let map = v["components"].as_object().unwrap();
            map.keys().cloned().collect()
        };
        let mut all = names(x);
        all.extend(names(y));
        for component in all {
            let (old, new) = (&x["components"][&component], &y["components"][&component]);
            if let Some(d) = difference(old, new, &component, tolerance) {
                problems
                    .entry(format!("{component} ({name})"))
                    .or_insert_with(|| format!("entité {} : {d}", x["id"]));
            }
        }
    }
}

/// Scènes dont la suite n'est pas la même d'une partie à l'autre, et pourquoi.
const NOT_COMPARED: [(&str, &str); 2] = [
    (
        "physics_500",
        "pile chaotique : les contacts en cours ne sont pas dans la scène",
    ),
    ("attrape-etoiles", "le script tire au hasard"),
];

/// Retire les compteurs propres à l'affichage, qui repartent de zéro sans rien changer au jeu.
fn forget_counters(scene: &mut Value) {
    for entity in scene["entities"].as_array_mut().unwrap() {
        if let Some(allure) = entity["components"].get_mut("Allure") {
            allure.as_object_mut().unwrap().remove("display_tick");
        }
    }
}

#[test]
fn a_saved_game_reloads_as_the_same_game() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let only = std::env::var("SE_REPRISE_SCENE").ok();
    let ticks: u64 = std::env::var("SE_REPRISE_TICKS")
        .ok()
        .and_then(|t| t.parse().ok())
        .unwrap_or(40);
    let dir = std::env::temp_dir().join(format!("se_reprise_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut files = Vec::new();
    scenes(&root.join("assets"), &mut files);
    scenes(&root.join("examples"), &mut files);
    let mut problems: BTreeMap<String, String> = BTreeMap::new();
    let mut played = 0;
    for file in files {
        let name = file.strip_prefix(&root).unwrap().display().to_string();
        if only.as_ref().is_some_and(|o| !name.contains(o)) {
            continue;
        }
        let load = |text: &str| {
            let mut state = EditorState::new(assets_of(&file), dir.join("mcp.toml")).unwrap();
            let engine = &mut state.engine;
            se_core::load_scene_str(&mut engine.world, &engine.registry, text, &name)
                .map(|_| state)
                .map_err(|e| e.to_string())
        };
        let mut state = match load(&std::fs::read_to_string(&file).unwrap()) {
            Ok(state) => state,
            // Composant connu du seul serveur.
            Err(e) if e.contains("composant « LivingCity » inconnu") => {
                println!("{name} : réservée au serveur");
                continue;
            }
            Err(e) => panic!("{e}"),
        };
        state.engine.run_ticks(ticks);
        let faults = state.engine.take_new_faults();
        assert!(faults.is_empty(), "{name} : {faults:?}");
        let first = save(&mut state);
        let mut again = load(&first.to_string()).unwrap();
        played += 1;
        compare(&first, &save(&mut again), 0.0, &name, &mut problems);
        // La partie rechargée continue comme si de rien n'était, à la même heure.
        let now = state.engine.tick_count();
        again.engine.world.resource_mut::<se_core::Tick>().0 = now;
        for game in [&mut state, &mut again] {
            game.engine.run_ticks(ticks);
        }
        if let Some((_, why)) = NOT_COMPARED.iter().find(|(n, _)| name.contains(n)) {
            println!("{name} : suite non comparée ({why})");
            continue;
        }
        let (mut on, mut resumed) = (save(&mut state), save(&mut again));
        for scene in [&mut on, &mut resumed] {
            forget_counters(scene);
        }
        compare(
            &on,
            &resumed,
            0.05,
            &format!("{name}, suite"),
            &mut problems,
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
    println!("{played} scènes jouées {ticks} ticks");
    assert!(played > 0, "aucune scène");
    let list: Vec<String> = problems.iter().map(|(k, v)| format!("{k} : {v}")).collect();
    assert!(list.is_empty(), "\n{}", list.join("\n"));
}

/// Au rechargement, les entités changent de numéro. Chaque composant qui en cite une autre
/// doit désigner la même ensuite, et ne rien désigner si elle a disparu.
///
/// `"$"` : l'entité citée. Un nouveau composant qui cite une entité s'ajoute ici.
#[test]
fn components_keep_pointing_at_the_same_entity() {
    let place = json!([0, 0, 0]);
    let cases = [
        (
            "Reach",
            json!({ "right": { "target": "$", "point": place } }),
        ),
        ("LookAt", json!({ "target": "$" })),
        (
            "LiquidTank",
            json!({ "size": [1, 1, 1], "outlet": { "diameter": 0.1, "length": 1, "into": "$" } }),
        ),
        ("Interaction", json!({ "partner": "$" })),
        ("CameraFollow", json!({ "target": "$" })),
        ("Perception", json!({ "percepts": [{ "entity": "$" }] })),
        ("Seats", json!({ "occupants": [null, "$"] })),
        ("Seated", json!({ "vehicle": "$", "seat": 0 })),
        ("NavGroup", json!({ "leader": "$" })),
        ("NavQueueTicket", json!({ "queue": "$" })),
        ("NavCover", json!({ "threats": ["$"] })),
        (
            "Joints3d",
            json!({ "links": [{ "kind": "fixed", "to": "$" }] }),
        ),
        (
            "Estate",
            json!({ "name": "a", "price": 1, "owner": "$", "keys": ["$"] }),
        ),
        (
            "Dispatch",
            json!({ "calls": [{ "id": 1, "service": "police", "caller": "$", "suspect": "$",
                "text": "a", "status": "open", "responder": "$", "tick": 1 }] }),
        ),
        (
            "LifeActivity",
            json!({ "activity": "a", "object": "$", "hours_left": 1 }),
        ),
        ("LifeObject", json!({ "activities": [], "users": ["$"] })),
        ("Party", json!({ "leader": "$", "members": ["$"] })),
        (
            "Combatant",
            json!({ "class": "a", "health": 1, "max_health": 1, "party": "$", "instance": "$" }),
        ),
        (
            "Monster",
            json!({ "kind": "a", "instance": "$", "health": 1, "threat": { "$": 2 } }),
        ),
        (
            "DungeonInstance",
            json!({ "dungeon": "a", "members": ["$"], "stage": 0, "monsters": ["$"],
                "state": "running", "rng": 1 }),
        ),
        (
            "AuctionHouse",
            json!({ "listings": [{ "id": 1, "seller": "$", "item": "a", "count": 1, "price": 1,
                "expires": 1 }] }),
        ),
        ("Resident", json!({ "home": "$", "friends": ["$"] })),
        ("Relationships", json!({ "with": { "$": {} } })),
    ];
    let dir = std::env::temp_dir().join(format!("se_reprise_liens_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let id_of = |state: &mut EditorState, name: &str| -> Option<u64> {
        se_command::assign_ids(&mut state.engine.world, &state.engine.registry);
        let world = &mut state.engine.world;
        let mut q = world.query::<(&se_ecs::Name, &se_ecs::EntityId)>();
        let found = q.iter(world).find(|(n, _)| n.0 == name);
        found.map(|(_, id)| id.0)
    };
    let mut problems = Vec::new();
    for (component, sample) in &cases {
        // Le numéro cité, tel que le composant l'écrit : clé de table, ou nombre.
        let citing = |id: u64| -> String {
            let text = sample.to_string().replace("\"$\":", &format!("\"{id}\":"));
            text.replace("\"$\"", &id.to_string())
        };
        for survives in [true, false] {
            let mut state = EditorState::new(dir.clone(), dir.join("mcp.toml")).unwrap();
            let engine = &mut state.engine;
            let world = &mut engine.world;
            let filler = ["a", "b", "c"].map(|n| world.spawn(se_ecs::Name::new(n)).id());
            let target = world.spawn(se_ecs::Name::new("cible")).id();
            world.spawn(se_ecs::Name::new("autre"));
            let id = id_of(&mut state, "cible").unwrap();
            let engine = &mut state.engine;
            let holder = engine.world.spawn(se_ecs::Name::new("porteur")).id();
            let value = serde_json::from_str(&citing(id)).unwrap();
            engine
                .registry
                .insert(&mut engine.world.entity_mut(holder), component, value)
                .unwrap_or_else(|e| panic!("{component} : {e}"));
            for entity in filler {
                engine.world.despawn(entity);
            }
            if !survives {
                engine.world.despawn(target);
            }
            let text = se_core::scene_to_string(&mut engine.world, &engine.registry).unwrap();

            let mut again = EditorState::new(dir.clone(), dir.join("mcp.toml")).unwrap();
            let engine = &mut again.engine;
            se_core::load_scene_str(&mut engine.world, &engine.registry, &text, component)
                .unwrap_or_else(|e| panic!("{component} : {e}\n{text}"));
            let new = id_of(&mut again, "cible");
            let engine = &mut again.engine;
            let mut q = engine
                .world
                .query::<(bevy_ecs::entity::Entity, &se_ecs::Name)>();
            let holder = q
                .iter(&engine.world)
                .find(|(_, n)| n.0 == "porteur")
                .unwrap()
                .0;
            let got = engine
                .registry
                .get(&engine.world, holder, component)
                .unwrap()
                .unwrap();
            // Ce qu'écrirait un composant neuf qui cite `id`.
            let expected = |id: u64| {
                let engine = &mut EditorState::new(dir.clone(), dir.join("mcp.toml"))
                    .unwrap()
                    .engine;
                let e = engine.world.spawn_empty().id();
                let value = serde_json::from_str(&citing(id)).unwrap();
                engine
                    .registry
                    .insert(&mut engine.world.entity_mut(e), component, value)
                    .unwrap();
                engine
                    .registry
                    .get(&engine.world, e, component)
                    .unwrap()
                    .unwrap()
            };
            match new {
                Some(new) if got != expected(new) => {
                    problems.push(format!("{component} : cible {id} devenue {new}, lu {got}"));
                }
                None if got == expected(id) => {
                    problems.push(format!("{component} : cite encore {id}, disparue"));
                }
                _ => {}
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

/// Une scène écrite à la main ou plus ancienne, sans « id » : le numéro cité est un rang.
#[test]
fn a_scene_without_ids_counts_its_entities() {
    let dir = std::env::temp_dir().join(format!("se_reprise_rang_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut state = EditorState::new(dir.clone(), dir.join("mcp.toml")).unwrap();
    let engine = &mut state.engine;
    let text = json!({ "version": se_core::SCENE_VERSION, "entities": [
        { "components": { "Name": "caméra", "CameraFollow": { "target": 3 } } },
        { "components": { "Name": "décor" } },
        { "components": { "Name": "héros" } },
    ]});
    se_core::load_scene_str(
        &mut engine.world,
        &engine.registry,
        &text.to_string(),
        "à la main",
    )
    .unwrap();
    let world = &mut engine.world;
    let mut q = world.query::<&se_script_api::CameraFollow>();
    let target = q.single(world).unwrap().target;
    let mut q = world.query::<(&se_ecs::Name, &se_ecs::EntityId)>();
    let (name, _) = q.iter(world).find(|(_, id)| **id == target).unwrap();
    assert_eq!(name.0, "héros");
    let _ = std::fs::remove_dir_all(&dir);
}
