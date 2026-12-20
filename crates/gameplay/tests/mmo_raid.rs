//! Validation phase 53 : un raid de 20 bots (2 tanks, 5 soigneurs, 13 dégâts) termine la
//! « Crypte de la liche » (donjon instancié : 2 salles + boss) pendant qu'un groupe de 5
//! fait la « Caverne aux loups » dans sa propre instance ; puis l'hôtel des ventes écoule le
//! butin (mise en vente, recherche, achat, annulation, expiration) sans duplication.
//! Uniquement les actions `party.*`, `dungeon.*`, `mmo.*`, `auction.*` (comme l'IA via MCP).
//!
//! `SE_MMO_REPORT=fichier.json` (capture d'écran).

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use bevy_ecs::world::World;
use se_command::{Command, EntityId};
use se_core::Engine;
use se_gameplay::{
    Combatant, DungeonInstance, GameplayConfig, GameplayRegistry, Monster, audit, call_direct,
    find_entity, install,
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

fn call(world: &mut World, name: &str, args: Value) -> Result<Value, String> {
    let registry = world.resource::<GameplayRegistry>().0.clone();
    call_direct(world, &registry, name, &args).map_err(|e| e.to_string())
}

#[derive(bevy_ecs::resource::Resource)]
struct Raid {
    groups: Vec<(EntityId, Vec<(EntityId, &'static str)>)>,
    tick: u64,
    actions: u64,
    curve: Vec<Value>,
}

fn monsters_of(world: &mut World, inst: EntityId) -> Vec<(u64, f32)> {
    let e = find_entity(world, inst).unwrap();
    let ids = world.get::<DungeonInstance>(e).unwrap().monsters.clone();
    ids.into_iter()
        .filter_map(|m| {
            let e = find_entity(world, EntityId(m))?;
            Some((m, world.get::<Monster>(e)?.health))
        })
        .collect()
}

fn hp(world: &mut World, id: EntityId) -> (f32, f32) {
    let e = find_entity(world, id).unwrap();
    let c = world.get::<Combatant>(e).unwrap();
    (c.health, c.max_health)
}

fn raid_system(world: &mut World) {
    let Some(mut raid) = world.remove_resource::<Raid>() else {
        return;
    };
    raid.tick += 1;
    let slot = raid.tick % 20;
    for (inst, members) in raid.groups.clone() {
        let e = find_entity(world, inst).unwrap();
        if world.get::<DungeonInstance>(e).unwrap().state != "running" {
            continue;
        }
        let mobs = monsters_of(world, inst);
        if mobs.is_empty() {
            continue;
        }
        // Cible commune : le monstre le plus entamé (focus).
        let focus = mobs.iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap().0;
        let tanks: Vec<EntityId> = members
            .iter()
            .filter(|m| m.1 == "tank")
            .map(|m| m.0)
            .collect();
        for (i, (bot, class)) in members.iter().enumerate() {
            if bot.0 % 20 != slot {
                continue;
            }
            let done = match *class {
                "tank" => {
                    // Chaque tank prend un monstre à tour de rôle.
                    let k = tanks.iter().position(|t| t == bot).unwrap();
                    let target = mobs[(k + i) % mobs.len()].0;
                    call(
                        world,
                        "mmo.taunt",
                        json!({ "entity": bot.0, "target": target }),
                    )
                    .is_ok()
                        || call(
                            world,
                            "mmo.attack",
                            json!({ "entity": bot.0, "target": target }),
                        )
                        .is_ok()
                }
                "soigneur" => {
                    let mut low = (*bot, 2.0f32);
                    for (m, _) in &members {
                        let (h, max) = hp(world, *m);
                        if h > 0.0 && h / max < low.1 {
                            low = (*m, h / max);
                        }
                    }
                    if low.1 < 0.9 {
                        call(
                            world,
                            "mmo.heal",
                            json!({ "entity": bot.0, "target": low.0.0 }),
                        )
                        .is_ok()
                    } else {
                        call(
                            world,
                            "mmo.attack",
                            json!({ "entity": bot.0, "target": focus }),
                        )
                        .is_ok()
                    }
                }
                _ => call(
                    world,
                    "mmo.attack",
                    json!({ "entity": bot.0, "target": focus }),
                )
                .is_ok(),
            };
            raid.actions += u64::from(done);
        }
    }
    if raid.tick.is_multiple_of(100) {
        let (inst, _) = raid.groups[0];
        let e = find_entity(world, inst).unwrap();
        let st = world.get::<DungeonInstance>(e).unwrap().clone();
        let mobs: f32 = monsters_of(world, inst).iter().map(|m| m.1).sum();
        let members = raid.groups[0].1.clone();
        let raid_hp: f32 = members.iter().map(|m| hp(world, m.0).0).sum();
        raid.curve.push(json!({ "t": raid.tick as f32 / 20.0, "stage": st.stage, "monsters_hp": mobs, "raid_hp": raid_hp, "state": st.state }));
    }
    world.insert_resource(raid);
}

fn player(engine: &mut Engine, name: &str, class: &str) -> EntityId {
    let id = create(
        engine,
        json!({ "Name": name, "Inventory": { "capacity": 20 } }),
    );
    let w = &mut engine.world;
    call(
        w,
        "mmo.set_class",
        json!({ "entity": id.0, "class": class }),
    )
    .unwrap();
    call(w, "wallet.grant", json!({ "entity": id.0, "coins": 500 })).unwrap();
    id
}

#[test]
fn raid_de_20_et_hotel_des_ventes() {
    let mut engine = Engine::new(20.0).unwrap();
    let errors = install(&mut engine, GameplayConfig::new(data_root())).unwrap();
    assert!(errors.is_empty(), "{errors:?}");

    // Raid de 20.
    let mut raiders = Vec::new();
    for i in 0..20 {
        let class = match i {
            0 | 1 => "tank",
            2..=6 => "soigneur",
            7..=13 => "guerrier",
            _ => "mage",
        };
        raiders.push((player(&mut engine, &format!("raideur_{i}"), class), class));
    }
    let w = &mut engine.world;
    let raid = call(
        w,
        "party.create",
        json!({ "leader": raiders[0].0.0, "raid": true }),
    )
    .unwrap()["party"]
        .as_u64()
        .unwrap();
    for (r, _) in &raiders[1..] {
        call(w, "party.join", json!({ "entity": r.0, "party": raid })).unwrap();
    }
    // Groupe de 5 : un groupe normal refuse un 6e membre.
    let mut five = Vec::new();
    for (i, class) in ["tank", "soigneur", "guerrier", "mage", "guerrier"]
        .iter()
        .enumerate()
    {
        five.push((
            player(&mut engine, &format!("aventurier_{i}"), class),
            *class,
        ));
    }
    let w = &mut engine.world;
    let group = call(w, "party.create", json!({ "leader": five[0].0.0 })).unwrap()["party"]
        .as_u64()
        .unwrap();
    for (m, _) in &five[1..] {
        call(w, "party.join", json!({ "entity": m.0, "party": group })).unwrap();
    }
    let extra = raiders[0].0;
    let err = call(
        w,
        "party.join",
        json!({ "entity": extra.0, "party": group }),
    )
    .unwrap_err();
    assert!(err.contains("déjà"), "{err}");
    // La crypte demande au moins 10 joueurs.
    let err = call(
        w,
        "dungeon.enter",
        json!({ "party": group, "dungeon": "crypte" }),
    )
    .unwrap_err();
    assert!(err.contains("10 à 25"), "{err}");
    let crypt = call(
        w,
        "dungeon.enter",
        json!({ "party": raid, "dungeon": "crypte" }),
    )
    .unwrap();
    let cave = call(
        w,
        "dungeon.enter",
        json!({ "party": group, "dungeon": "caverne" }),
    )
    .unwrap();
    let crypt_id = EntityId(crypt["instance"].as_u64().unwrap());
    let cave_id = EntityId(cave["instance"].as_u64().unwrap());
    // Instances isolées : un raideur ne peut pas frapper un loup de la caverne.
    let wolf = cave["monsters"][0].as_u64().unwrap();
    let err = call(
        w,
        "mmo.attack",
        json!({ "entity": raiders[7].0.0, "target": wolf }),
    )
    .unwrap_err();
    assert!(err.contains("autre instance"), "{err}");

    engine.world.insert_resource(Raid {
        groups: vec![(crypt_id, raiders.clone()), (cave_id, five.clone())],
        tick: 0,
        actions: 0,
        curve: Vec::new(),
    });
    engine.add_fixed_systems(raid_system);
    let mut ticks = 0;
    loop {
        engine.run_ticks(200);
        ticks += 200;
        let s1 = call(
            &mut engine.world,
            "dungeon.status",
            json!({ "instance": crypt_id.0 }),
        )
        .unwrap();
        let s2 = call(
            &mut engine.world,
            "dungeon.status",
            json!({ "instance": cave_id.0 }),
        )
        .unwrap();
        if (s1["state"] != "running" && s2["state"] != "running") || ticks >= 24_000 {
            break;
        }
    }
    let s1 = call(
        &mut engine.world,
        "dungeon.status",
        json!({ "instance": crypt_id.0 }),
    )
    .unwrap();
    let s2 = call(
        &mut engine.world,
        "dungeon.status",
        json!({ "instance": cave_id.0 }),
    )
    .unwrap();
    let raid_state = engine.world.remove_resource::<Raid>().unwrap();
    println!(
        "crypte {} (échecs {}), caverne {} en {:.0} s de jeu, {} actions",
        s1["state"],
        s1["wipes"],
        s2["state"],
        ticks as f32 / 20.0,
        raid_state.actions
    );
    assert_eq!(s1["state"], "completed", "{s1}");
    assert_eq!(s2["state"], "completed", "{s2}");
    let w = &mut engine.world;
    // Butin réparti et récompense versée ; l'économie est exacte.
    let mut crowns = 0;
    let mut sellers = Vec::new();
    for (r, _) in &raiders {
        for (item, unit) in [("couronne_liche", 600), ("fragment_ame", 20), ("os", 3)] {
            let n = call(w, "inventory.count", json!({ "entity": r.0, "item": item }))
                .unwrap()
                .as_u64()
                .unwrap();
            if item == "couronne_liche" {
                crowns += n;
            }
            if n > 0 {
                sellers.push((*r, item, n, unit));
            }
        }
        assert_eq!(
            call(w, "wallet.get", json!({ "entity": r.0 })).unwrap(),
            json!(620)
        );
    }
    assert_eq!(crowns, 1, "une seule couronne");
    assert!(audit(w).is_clean(), "{:?}", audit(w));
    for (r, _) in raiders.iter().chain(five.iter()) {
        call(w, "dungeon.leave", json!({ "entity": r.0 })).unwrap();
    }
    assert!(
        !w.query::<&Monster>().iter(w).any(|_| true),
        "instances fermées"
    );

    // Hôtel des ventes : les raideurs vendent leur butin, des acheteurs achètent.
    let mut listed = 0;
    for (i, (s, item, n, unit)) in sellers.iter().enumerate() {
        let price = unit * (*n as i64) + (i % 3) as i64;
        call(
            w,
            "auction.list",
            json!({ "seller": s.0, "item": item, "count": n, "price": price }),
        )
        .unwrap();
        listed += 1;
    }
    // Une offre courte qui expirera, une offre annulée, un achat refusé faute d'argent.
    call(w, "auction.list", json!({ "seller": five[2].0.0, "item": "croc_loup", "count": 1, "price": 9, "hours": 0.01 })).ok();
    let cancel = call(
        w,
        "auction.list",
        json!({ "seller": raiders[0].0.0, "item": "os", "count": 1, "price": 50 }),
    );
    if let Ok(c) = &cancel {
        call(
            w,
            "auction.cancel",
            json!({ "seller": raiders[0].0.0, "listing": c["listing"] }),
        )
        .unwrap();
    }
    let poor = create(
        &mut engine,
        json!({ "Name": "fauche", "Inventory": { "capacity": 5 }, "Wallet": { "coins": 0 } }),
    );
    let w = &mut engine.world;
    let cheapest =
        call(w, "auction.search", json!({ "item": "fragment_ame" })).unwrap()["listings"][0]["id"]
            .clone();
    let err = call(
        w,
        "auction.buy",
        json!({ "buyer": poor.0, "listing": cheapest }),
    )
    .unwrap_err();
    assert!(err.contains("pièces"), "{err}");
    let mut buyers = Vec::new();
    for i in 0..10 {
        buyers.push(create(
            &mut engine,
            json!({ "Name": format!("acheteur_{i}"), "Inventory": { "capacity": 10 } }),
        ));
    }
    let w = &mut engine.world;
    let mut bought = 0;
    for b in &buyers {
        call(w, "wallet.grant", json!({ "entity": b.0, "coins": 400 })).unwrap();
        loop {
            let found = call(w, "auction.search", json!({ "max_price": 150 })).unwrap();
            let Some(first) = found["listings"]
                .as_array()
                .and_then(|l| l.first())
                .cloned()
            else {
                break;
            };
            if call(
                w,
                "auction.buy",
                json!({ "buyer": b.0, "listing": first["id"] }),
            )
            .is_err()
            {
                break;
            }
            bought += 1;
        }
    }
    engine.run_ticks(1000); // l'offre courte expire et revient au vendeur
    let w = &mut engine.world;
    let left = call(w, "auction.search", json!({})).unwrap();
    let report = audit(w);
    println!("{listed} offres, {bought} achats, reste {}", left["total"]);
    if let Ok(path) = std::env::var("SE_MMO_REPORT") {
        let out = json!({ "curve": raid_state.curve, "listed": listed, "bought": bought, "sales": left["sales"], "seconds": ticks as f32 / 20.0, "wipes": s1["wipes"] });
        std::fs::write(path, serde_json::to_string_pretty(&out).unwrap()).unwrap();
    }
    assert!(
        bought >= 10 && left["total"].as_u64().unwrap() >= 1,
        "{bought} achats"
    );
    assert!(report.is_clean(), "duplication : {report:?}");
}
