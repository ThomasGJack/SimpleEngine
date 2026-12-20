//! Validation phase 50 : un bot survit 3 jours de jeu (jour = 20 min, 72 000 ticks à 20 Hz)
//! en récoltant, cultivant et chassant, uniquement avec les actions `survival.*`,
//! `craft.start` et `inventory.take` (les mêmes que l'IA via MCP).
//!
//! `SE_SURVIVAL_REPORT=fichier.json` écrit la courbe des besoins vitaux (capture d'écran).

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use bevy_ecs::world::World;
use se_command::{Command, EntityId};
use se_core::Engine;
use se_gameplay::{
    Crop, GameplayConfig, GameplayRegistry, Inventory, Vitals, call_direct, find_entity, install,
};
use serde_json::{Value, json};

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

fn call(world: &mut World, name: &str, args: Value) -> Option<Value> {
    let registry = world.resource::<GameplayRegistry>().0.clone();
    call_direct(world, &registry, name, &args).ok()
}

#[derive(Default, Debug)]
struct Stats {
    gathered: u64,
    eaten: u64,
    planted: u64,
    harvested: u64,
    kills: u64,
    cooked: u64,
    min_health: f32,
}

#[derive(bevy_ecs::resource::Resource)]
struct Bot {
    id: EntityId,
    nodes: Vec<(String, EntityId)>,
    crops: Vec<u64>,
    tick: u64,
    stats: Stats,
    curve: Vec<Value>,
}

fn held(world: &mut World, id: EntityId, item: &str) -> u64 {
    let e = find_entity(world, id).unwrap();
    world.get::<Inventory>(e).map_or(0, |i| i.count(item))
}

fn vitals(world: &mut World, id: EntityId) -> Vitals {
    let e = find_entity(world, id).unwrap();
    world.get::<Vitals>(e).cloned().unwrap()
}

fn gather(world: &mut World, bot: &mut Bot, kind: &str) -> bool {
    let nodes: Vec<EntityId> = bot
        .nodes
        .iter()
        .filter(|(k, _)| k == kind)
        .map(|(_, n)| *n)
        .collect();
    for n in nodes {
        if call(
            world,
            "survival.gather",
            json!({ "entity": bot.id.0, "node": n.0 }),
        )
        .is_some()
        {
            bot.stats.gathered += 1;
            return true;
        }
    }
    false
}

fn eat(world: &mut World, bot: &mut Bot, items: &[&str]) -> bool {
    for item in items {
        if held(world, bot.id, item) > 0
            && call(
                world,
                "survival.eat",
                json!({ "entity": bot.id.0, "item": item }),
            )
            .is_some()
        {
            bot.stats.eaten += 1;
            return true;
        }
    }
    false
}

fn creatures(world: &mut World) -> Vec<u64> {
    let mut q = world.query::<(&EntityId, &se_gameplay::Creature)>();
    q.iter(world).map(|(id, _)| id.0).collect()
}

fn crop_state(world: &mut World, id: u64) -> Option<Crop> {
    let e = find_entity(world, EntityId(id))?;
    world.get::<Crop>(e).cloned()
}

/// Une décision par seconde de jeu.
fn bot_system(world: &mut World) {
    let mut bot = world.remove_resource::<Bot>().unwrap();
    bot.tick += 1;
    if !bot.tick.is_multiple_of(20) {
        world.insert_resource(bot);
        return;
    }
    let me = bot.id;
    let v = vitals(world, me);
    bot.stats.min_health = bot.stats.min_health.min(v.health);
    if bot.tick.is_multiple_of(1200) {
        bot.curve.push(json!({
            "minute": bot.tick / 1200,
            "health": v.health, "hunger": v.hunger, "thirst": v.thirst,
        }));
    }
    let id = me.0;
    // Inventaire plein : jeter le surplus le plus abondant (bois, blé, pierre).
    let e = find_entity(world, me).unwrap();
    let full = world
        .get::<Inventory>(e)
        .is_some_and(|i| i.slots.iter().filter(|s| s.is_some()).count() + 2 >= i.capacity as usize);
    if full {
        for item in ["ble", "bois", "cuir", "graine_ble"] {
            let n = held(world, me, item);
            if n > 5 {
                call(
                    world,
                    "inventory.take",
                    json!({ "entity": id, "item": item, "count": n - 5 }),
                );
            }
        }
    }
    let done = if v.thirst < 60.0 {
        eat(world, &mut bot, &["eau"]) || gather(world, &mut bot, "source")
    } else if v.hunger < 60.0 {
        eat(world, &mut bot, &["viande_cuite", "pain", "pomme", "baie"])
    } else {
        false
    };
    if !done {
        // Une activité différente chaque seconde, à tour de rôle.
        match (bot.tick / 20) % 6 {
            // Cuisine.
            0 => {
                if held(world, me, "viande_crue") > 0
                    && held(world, me, "bois") > 0
                    && call(
                        world,
                        "craft.start",
                        json!({ "entity": id, "recipe": "viande_cuite" }),
                    )
                    .is_some()
                {
                    bot.stats.cooked += 1;
                } else {
                    gather(world, &mut bot, "arbre");
                }
            }
            // Agriculture : récolter, arroser, planter.
            1 => {
                bot.crops
                    .retain(|c| find_entity(world, EntityId(*c)).is_some());
                let mut acted = false;
                for c in bot.crops.clone() {
                    let Some(state) = crop_state(world, c) else {
                        continue;
                    };
                    if state.growth >= 1.0 {
                        if call(
                            world,
                            "survival.harvest",
                            json!({ "entity": id, "crop": c }),
                        )
                        .is_some()
                        {
                            bot.stats.harvested += 1;
                            acted = true;
                            break;
                        }
                    } else if state.water <= 0.0 {
                        if held(world, me, "eau") < 2 {
                            gather(world, &mut bot, "source");
                        }
                        if call(world, "survival.water", json!({ "entity": id, "crop": c }))
                            .is_some()
                        {
                            acted = true;
                            break;
                        }
                    }
                }
                if !acted && bot.crops.len() < 3 && held(world, me, "graine_ble") > 0 {
                    if let Some(r) = call(
                        world,
                        "survival.plant",
                        json!({ "entity": id, "crop": "ble" }),
                    ) {
                        bot.crops.push(r["crop"].as_u64().unwrap());
                        bot.stats.planted += 1;
                    }
                } else if !acted {
                    gather(world, &mut bot, "herbes_hautes");
                }
            }
            // Cueillette.
            2 => {
                let _ =
                    gather(world, &mut bot, "pommier") || gather(world, &mut bot, "buisson_baies");
            }
            // Chasse.
            3 | 4 => {
                if let Some(target) = creatures(world).first().copied()
                    && let Some(r) = call(
                        world,
                        "survival.attack",
                        json!({ "entity": id, "target": target }),
                    )
                    && r["killed"] == true
                {
                    bot.stats.kills += 1;
                }
            }
            // Réserve d'eau.
            _ => {
                if held(world, me, "eau") < 4 {
                    gather(world, &mut bot, "source");
                }
            }
        }
    }
    world.insert_resource(bot);
}

#[test]
fn un_bot_survit_trois_jours() {
    let mut engine = Engine::new(20.0).unwrap();
    let errors = install(&mut engine, GameplayConfig::new(data_root())).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let player = create(
        &mut engine,
        json!({ "Name": "survivant", "Transform": { "translation": [0.0, 0.0] } }),
    );
    call(
        &mut engine.world,
        "survival.spawn_player",
        json!({ "entity": player.0 }),
    )
    .unwrap();
    // Témoin : un survivant qui ne fait rien doit mourir de soif.
    let idle = create(&mut engine, json!({ "Name": "temoin" }));
    call(
        &mut engine.world,
        "survival.spawn_player",
        json!({ "entity": idle.0 }),
    )
    .unwrap();
    let mut nodes = Vec::new();
    let layout = [
        ("source", 1.5, 0.0),
        ("arbre", -1.5, 0.0),
        ("pommier", 0.0, 1.5),
        ("buisson_baies", 0.0, -1.5),
        ("herbes_hautes", 1.0, 1.0),
        ("herbes_hautes", -1.0, -1.0),
    ];
    for (kind, x, y) in layout {
        let r = call(
            &mut engine.world,
            "survival.place",
            json!({ "what": "node", "kind": kind, "x": x, "y": y }),
        )
        .unwrap();
        nodes.push((kind.to_owned(), EntityId(r["entity"].as_u64().unwrap())));
    }
    for (kind, every) in [("lapin", 90.0), ("cerf", 300.0)] {
        call(
            &mut engine.world,
            "survival.place",
            json!({ "what": "spawner", "kind": kind, "x": 0.0, "y": 0.5, "max": 2, "every": every }),
        )
        .unwrap();
    }
    engine.world.insert_resource(Bot {
        id: player,
        nodes,
        crops: Vec::new(),
        tick: 0,
        stats: Stats {
            min_health: 100.0,
            ..Stats::default()
        },
        curve: Vec::new(),
    });
    engine.add_fixed_systems(bot_system);

    let ticks: u64 = std::env::var("SE_SURVIVAL_TICKS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(72_100);
    engine.run_ticks(ticks);

    let time = call(&mut engine.world, "survival.time", json!({})).unwrap();
    let status = call(
        &mut engine.world,
        "survival.status",
        json!({ "entity": player.0 }),
    )
    .unwrap();
    let idle_status = call(
        &mut engine.world,
        "survival.status",
        json!({ "entity": idle.0 }),
    )
    .unwrap();
    let bot = engine.world.remove_resource::<Bot>().unwrap();
    let s = &bot.stats;
    println!("jour {time} · état {status} · {s:?}");
    if let Ok(path) = std::env::var("SE_SURVIVAL_REPORT") {
        let report = json!({ "stats": format!("{s:?}"), "curve": bot.curve, "time": time });
        std::fs::write(path, serde_json::to_string_pretty(&report).unwrap()).unwrap();
    }
    if ticks >= 72_100 {
        assert_eq!(time["day"], 3, "3 jours écoulés");
        assert_eq!(
            idle_status["dead"], true,
            "sans rien faire, on meurt : {idle_status}"
        );
    }
    assert_eq!(status["dead"], false, "le bot est mort : {s:?}");
    assert!(s.min_health > 0.0, "{s:?}");
    assert!(s.gathered > 0 && s.eaten > 0, "récolte et repas : {s:?}");
    assert!(s.planted > 0 && s.harvested > 0, "agriculture : {s:?}");
    assert!(s.kills > 0 && s.cooked > 0, "chasse et cuisine : {s:?}");
}
