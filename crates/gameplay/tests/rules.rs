//! Règles d'inventaire, d'artisanat et d'économie, cas limites compris (phase 107) : aucune
//! action refusée ne modifie le monde, aucun montant ne déborde, et un blocage chez un joueur
//! (inventaire plein, déconnexion) ne bloque pas les autres.

#![allow(clippy::unwrap_used)]

use bevy_ecs::component::Component;
use bevy_ecs::world::World;
use se_command::{Command, EntityId};
use se_core::Engine;
use se_gameplay::{
    AuctionHouse, Combatant, Crafting, DataFile, DungeonInstance, GameData, GameEvents,
    GameplayConfig, GameplayError, GameplayRegistry, Inventory, ItemStack, Job, MAX_COINS, Party,
    QuestLog, Shop, SkillDef, Tx, Vitals, Wallet, audit, call_direct, find_entity, install,
};
use serde_json::{Value, json};

fn engine() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    install(&mut engine, GameplayConfig::new("dossier-absent")).unwrap();
    let file: DataFile = serde_json::from_value(json!({
        "version": 1,
        "items": [
            {"id": "bois", "max_stack": 10, "value": 2},
            {"id": "planche", "max_stack": 10, "value": 5},
            {"id": "sable", "max_stack": 4_294_967_295u32, "value": 1},
            {"id": "lingot", "max_stack": 1, "value": 1_000_000_000_000i64},
        ],
        "recipes": [
            {"id": "planches", "inputs": [{"item": "bois", "count": 2}],
             "outputs": [{"item": "planche", "count": 3}]},
            {"id": "planches_lentes", "inputs": [{"item": "bois", "count": 2}],
             "outputs": [{"item": "planche", "count": 3}], "duration": 1.0},
            {"id": "tas", "inputs": [], "outputs": [{"item": "sable", "count": 3}]},
        ],
        "skills": [{"id": "forge"}],
        "jobs": [{"id": "mineur", "salary": 10, "pay_every": 1.0}],
        "quests": [{
            "id": "chasse",
            "objectives": [{"id": "loups", "kind": "kill", "target": "loup"}],
            "rewards": {"items": [{"item": "bois", "count": 5}], "coins": 7}
        }],
        "dialogues": [{"id": "peage", "start": "n", "nodes": [
            {"id": "n", "text": "10 pièces", "actions": [{"give_coins": -10}]}
        ]}],
        "creatures": [{"id": "loup", "health": 5.0, "drops": [{"item": "bois", "count": 1}]}],
        "classes": [{"id": "tank", "health": 100.0, "attack": 50.0}],
        "monsters": [{"id": "rat", "health": 10.0, "damage": 1000.0, "attack_every": 0.1}],
        "dungeons": [{"id": "cave", "encounters": [{"monsters": ["rat"]}], "reward_coins": 5}],
    }))
    .unwrap();
    engine
        .world
        .resource_mut::<GameData>()
        .merge(file, "test")
        .unwrap();
    engine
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

fn player(engine: &mut Engine, coins: i64) -> EntityId {
    create(
        engine,
        json!({ "Inventory": {"capacity": 3}, "Wallet": {"coins": coins} }),
    )
}

fn call(world: &mut World, name: &str, args: Value) -> Result<Value, GameplayError> {
    let registry = world.resource::<GameplayRegistry>().0.clone();
    call_direct(world, &registry, name, &args)
}

fn read<T: Component + Clone>(world: &mut World, id: EntityId) -> T {
    let e = find_entity(world, id).unwrap();
    world.get::<T>(e).unwrap().clone()
}

fn coins(world: &mut World, id: EntityId) -> i64 {
    read::<Wallet>(world, id).coins
}

fn count(world: &mut World, id: EntityId, item: &str) -> u64 {
    read::<Inventory>(world, id).count(item)
}

fn delete(engine: &mut Engine, id: EntityId) {
    Command::DeleteEntity { id }
        .apply(&mut engine.world, &engine.registry)
        .unwrap();
}

/// L'audit doit rester exact, une fois les pièces et objets de départ déduits.
fn mismatch(world: &mut World) -> (i64, std::collections::BTreeMap<String, i64>) {
    let r = audit(world);
    (r.coin_mismatch, r.item_mismatches)
}

// --- Économie -----------------------------------------------------------------------------

#[test]
fn gain_above_the_limit_is_refused_with_a_clear_message() {
    let mut e = engine();
    let w = &mut e;
    let rich = player(w, MAX_COINS - 5);
    let err = call(
        &mut w.world,
        "wallet.grant",
        json!({"entity": rich.0, "coins": 6}),
    )
    .unwrap_err()
    .to_string();
    assert!(
        err.contains("gain refusé") && err.contains(&MAX_COINS.to_string()),
        "{err}"
    );
    assert_eq!(coins(&mut w.world, rich), MAX_COINS - 5);
    // Jusqu'à la limite exacte, le gain passe.
    call(
        &mut w.world,
        "wallet.grant",
        json!({"entity": rich.0, "coins": 5}),
    )
    .unwrap();
    assert_eq!(coins(&mut w.world, rich), MAX_COINS);
    // Un montant hors de portée d'un entier 64 bits n'est pas arrondi en silence.
    for huge in [json!(i64::MAX), json!(1e30)] {
        assert!(
            call(
                &mut w.world,
                "wallet.grant",
                json!({"entity": rich.0, "coins": huge})
            )
            .is_err()
        );
    }
    assert_eq!(coins(&mut w.world, rich), MAX_COINS);
}

#[test]
fn payment_to_a_full_wallet_moves_nothing() {
    let mut e = engine();
    let from = player(&mut e, 100);
    let to = player(&mut e, MAX_COINS);
    let w = &mut e.world;
    assert!(
        call(
            w,
            "wallet.pay",
            json!({"from": from.0, "to": to.0, "coins": 1})
        )
        .is_err()
    );
    assert!(
        call(
            w,
            "trade.exchange",
            json!({"a": from.0, "b": to.0, "a_coins": 1})
        )
        .is_err()
    );
    assert!(
        call(
            w,
            "trade.exchange",
            json!({"a": from.0, "b": to.0, "a_coins": i64::MAX, "b_coins": i64::MAX})
        )
        .is_err()
    );
    assert_eq!(coins(w, from), 100);
    assert_eq!(coins(w, to), MAX_COINS);
    // Sans argent, avec un montant nul ou négatif, vers soi-même : refusé.
    for (a, b, n) in [(from, to, 101), (from, to, 0), (to, from, -5), (to, to, 1)] {
        assert!(call(w, "wallet.pay", json!({"from": a.0, "to": b.0, "coins": n})).is_err());
    }
}

#[test]
fn shop_prices_and_stocks_never_overflow() {
    let mut e = engine();
    let shop = create(&mut e, json!({}));
    let buyer = player(&mut e, 1_000);
    call(
        &mut e.world,
        "shop.open",
        json!({"entity": shop.0, "coins": 10, "entries": [
            {"item": "lingot", "stock": 3, "price": i64::MAX},
            {"item": "sable", "stock": u32::MAX, "price": 1},
        ]}),
    )
    .unwrap();
    let w = &mut e.world;
    // Trois lingots au prix maximal : le total est plafonné, pas négatif.
    let err = call(
        w,
        "shop.buy",
        json!({"buyer": buyer.0, "shop": shop.0, "item": "lingot", "count": 3}),
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("pas assez de pièces"), "{err}");
    // Le stock plein refuse la revente sans rien prendre au vendeur.
    call(
        w,
        "inventory.give",
        json!({"entity": buyer.0, "item": "sable", "count": 2}),
    )
    .unwrap();
    let err = call(
        w,
        "shop.sell",
        json!({"seller": buyer.0, "shop": shop.0, "item": "sable", "count": 2}),
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("limite"), "{err}");
    assert_eq!(count(w, buyer, "sable"), 2);
    assert_eq!(coins(w, buyer), 1_000);
}

#[test]
fn buying_and_selling_conserves_everything_and_never_profits() {
    let mut e = engine();
    let shop = create(&mut e, json!({}));
    let p = player(&mut e, 0);
    let w = &mut e.world;
    call(w, "wallet.grant", json!({"entity": p.0, "coins": 500})).unwrap();
    call(
        w,
        "shop.open",
        json!({"entity": shop.0, "coins": 500, "buy_ratio": 1.0,
            "entries": [{"item": "bois", "stock": 10, "price": 7}]}),
    )
    .unwrap();
    for _ in 0..20 {
        call(
            w,
            "shop.buy",
            json!({"buyer": p.0, "shop": shop.0, "item": "bois", "count": 9}),
        )
        .unwrap();
        call(
            w,
            "shop.sell",
            json!({"seller": p.0, "shop": shop.0, "item": "bois", "count": 9}),
        )
        .unwrap();
        assert!(coins(w, p) <= 500, "aucun gain en achetant puis revendant");
    }
    assert_eq!(read::<Shop>(w, shop).entries[0].stock, 10);
    assert!(audit(w).is_clean());
}

#[test]
fn a_toll_in_a_dialogue_keeps_the_audit_exact() {
    let mut e = engine();
    let p = player(&mut e, 0);
    let w = &mut e.world;
    call(w, "wallet.grant", json!({"entity": p.0, "coins": 25})).unwrap();
    call(
        w,
        "dialogue.start",
        json!({"entity": p.0, "dialogue": "peage"}),
    )
    .unwrap();
    assert_eq!(coins(w, p), 15);
    assert_eq!(mismatch(w).0, 0);
}

#[test]
fn a_full_wallet_does_not_retry_the_salary_every_tick() {
    let mut e = engine();
    let p = player(&mut e, MAX_COINS);
    call(
        &mut e.world,
        "job.join",
        json!({"entity": p.0, "job": "mineur"}),
    )
    .unwrap();
    e.run_ticks(45);
    let job: Job = read(&mut e.world, p);
    assert!(job.next_pay > 0.0, "prochaine paie programmée : {job:?}");
    assert_eq!(job.paychecks, 2);
    assert_eq!(coins(&mut e.world, p), MAX_COINS);
}

#[test]
fn auction_prices_are_bounded_and_sorted_without_overflow() {
    let mut e = engine();
    let s = player(&mut e, MAX_COINS);
    let w = &mut e.world;
    call(
        w,
        "inventory.give",
        json!({"entity": s.0, "item": "sable", "count": 4_000_000_000u32}),
    )
    .unwrap();
    assert!(
        call(
            w,
            "auction.list",
            json!({"seller": s.0, "item": "sable", "count": 1, "price": i64::MAX})
        )
        .is_err()
    );
    for (n, price) in [
        (3_000_000_000u32, MAX_COINS / 2),
        (1, MAX_COINS / 2),
        (2, 1),
    ] {
        call(
            w,
            "auction.list",
            json!({"seller": s.0, "item": "sable", "count": n, "price": price}),
        )
        .unwrap();
    }
    let found = call(w, "auction.search", json!({})).unwrap();
    let order: Vec<u64> = found["listings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["count"].as_u64().unwrap())
        .collect();
    assert_eq!(order, [2, 3_000_000_000, 1], "moins cher à l'unité d'abord");
}

#[test]
fn an_absent_seller_does_not_block_other_expirations() {
    let mut e = engine();
    let gone = player(&mut e, 100);
    let here = player(&mut e, 100);
    for s in [gone, here] {
        call(
            &mut e.world,
            "inventory.give",
            json!({"entity": s.0, "item": "bois", "count": 4}),
        )
        .unwrap();
        call(
            &mut e.world,
            "auction.list",
            json!({"seller": s.0, "item": "bois", "count": 4, "price": 10, "hours": 0.01}),
        )
        .unwrap();
    }
    delete(&mut e, gone);
    e.run_ticks(800);
    assert_eq!(count(&mut e.world, here, "bois"), 4, "objets rendus");
    let mut q = e.world.query::<&AuctionHouse>();
    let ah = q.single(&e.world).unwrap();
    assert_eq!(ah.listings.len(), 1);
    assert!(ah.listings[0].expired && ah.listings[0].seller == gone.0);
}

// --- Inventaire ---------------------------------------------------------------------------

#[test]
fn inventory_add_and_remove_are_all_or_nothing() {
    let mut inv = Inventory::new(2);
    inv.add("bois", 15, 10).unwrap();
    assert_eq!(inv.count("bois"), 15);
    assert_eq!(inv.room_for("bois", 10), 5);
    let before = inv.clone();
    assert!(inv.add("bois", 6, 10).is_err());
    assert!(inv.add("planche", 1, 10).is_err());
    assert!(inv.remove("bois", 16).is_err());
    assert_eq!(inv, before);
    inv.remove("bois", 6).unwrap();
    assert_eq!(inv.slots, [Some(ItemStack::new("bois", 9)), None]);
    // Deux retraits du même objet dans une liste s'additionnent.
    assert!(
        inv.remove_all(&[ItemStack::new("bois", 5), ItemStack::new("bois", 5)])
            .is_err()
    );
    assert_eq!(inv.count("bois"), 9);
}

#[test]
fn inventory_counts_beyond_32_bits() {
    let mut inv = Inventory::new(3);
    for _ in 0..3 {
        inv.add("sable", u32::MAX, u32::MAX).unwrap();
    }
    assert_eq!(inv.count("sable"), 3 * u64::from(u32::MAX));
    assert!(inv.add("sable", 1, u32::MAX).is_err());
}

#[test]
fn a_transfer_without_room_leaves_both_sides_untouched() {
    let mut e = engine();
    let a = player(&mut e, 0);
    let b = player(&mut e, 0);
    let w = &mut e.world;
    for (id, n) in [(a, 10), (b, 25)] {
        call(
            w,
            "inventory.give",
            json!({"entity": id.0, "item": "bois", "count": n}),
        )
        .unwrap();
    }
    let args = |n: u32| json!({"from": a.0, "to": b.0, "item": "bois", "count": n});
    assert!(call(w, "inventory.transfer", args(6)).is_err());
    assert_eq!((count(w, a, "bois"), count(w, b, "bois")), (10, 25));
    call(w, "inventory.transfer", args(5)).unwrap();
    assert_eq!((count(w, a, "bois"), count(w, b, "bois")), (5, 30));
    assert!(audit(w).is_clean());
}

// --- Artisanat ----------------------------------------------------------------------------

#[test]
fn crafting_consumes_exactly_and_refuses_cleanly() {
    let mut e = engine();
    let p = player(&mut e, 0);
    let w = &mut e.world;
    call(
        w,
        "inventory.give",
        json!({"entity": p.0, "item": "bois", "count": 7}),
    )
    .unwrap();
    let craft = |n: u32| json!({"entity": p.0, "recipe": "planches", "times": n});
    assert!(call(w, "craft.start", craft(4)).is_err(), "8 bois demandés");
    assert_eq!(count(w, p, "bois"), 7);
    call(w, "craft.start", craft(3)).unwrap();
    assert_eq!((count(w, p, "bois"), count(w, p, "planche")), (1, 9));
    assert!(audit(w).is_clean());
}

#[test]
fn crafting_a_quantity_beyond_the_limit_is_refused() {
    let mut e = engine();
    let p = player(&mut e, 0);
    let w = &mut e.world;
    // 3 × 1 500 000 000 dépasse 32 bits : autrefois arrondi en silence au maximum.
    for (recipe, times) in [("tas", 1_500_000_000u32), ("planches", u32::MAX)] {
        let err = call(
            w,
            "craft.start",
            json!({"entity": p.0, "recipe": recipe, "times": times}),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("quantité trop grande"), "{err}");
    }
    assert_eq!(count(w, p, "sable"), 0);
}

#[test]
fn cancelling_a_long_craft_refunds_the_remaining_ingredients() {
    let mut e = engine();
    let p = player(&mut e, 0);
    call(
        &mut e.world,
        "inventory.give",
        json!({"entity": p.0, "item": "bois", "count": 6}),
    )
    .unwrap();
    call(
        &mut e.world,
        "craft.start",
        json!({"entity": p.0, "recipe": "planches_lentes", "times": 3}),
    )
    .unwrap();
    e.run_ticks(25);
    let w = &mut e.world;
    assert_eq!((count(w, p, "bois"), count(w, p, "planche")), (0, 3));
    call(w, "craft.cancel", json!({"entity": p.0})).unwrap();
    assert_eq!((count(w, p, "bois"), count(w, p, "planche")), (4, 3));
    assert!(read::<Crafting>(w, p).queue.is_empty());
    assert!(audit(w).is_clean());
}

// --- Progression, quêtes, combat ----------------------------------------------------------

#[test]
fn skill_levels_follow_the_formula_and_survive_extreme_settings() {
    let def = |max_level, xp_base| SkillDef {
        id: "forge".into(),
        name: String::new(),
        max_level,
        xp_base,
    };
    let normal = def(100, 100);
    for (xp, level) in [
        (0, 0),
        (99, 0),
        (100, 1),
        (299, 1),
        (300, 2),
        (505_000, 100),
    ] {
        assert_eq!(normal.level_for(xp), level, "{xp} points");
    }
    assert_eq!(normal.level_for(u64::MAX), 100);
    assert_eq!(def(u32::MAX, u64::MAX).level_for(u64::MAX), 1);
    assert_eq!(def(u32::MAX, 1).level_for(u64::MAX), u32::MAX);

    let mut e = engine();
    let p = player(&mut e, 0);
    for _ in 0..2 {
        call(
            &mut e.world,
            "skill.add_xp",
            json!({"entity": p.0, "skill": "forge", "xp": u64::MAX}),
        )
        .unwrap();
    }
}

#[test]
fn a_full_inventory_keeps_quest_progress_and_pays_later() {
    let mut e = engine();
    let p = player(&mut e, 0);
    call(
        &mut e.world,
        "inventory.give",
        json!({"entity": p.0, "item": "bois", "count": 30}),
    )
    .unwrap();
    call(
        &mut e.world,
        "quest.accept",
        json!({"entity": p.0, "quest": "chasse"}),
    )
    .unwrap();
    // Le loup meurt même si son butin ne rentre pas.
    let wolf = create(&mut e, json!({"Creature": {"kind": "loup", "health": 5.0}}));
    let hit = call(
        &mut e.world,
        "survival.attack",
        json!({"entity": p.0, "target": wolf.0}),
    )
    .unwrap();
    assert_eq!(hit["killed"], json!(true));
    assert_eq!(hit["drops"], json!([]));
    e.run_ticks(30);
    let log: QuestLog = read(&mut e.world, p);
    assert_eq!(log.active[0].progress, [1], "la victoire n'est pas perdue");
    assert_eq!(
        coins(&mut e.world, p),
        0,
        "aucune récompense à moitié donnée"
    );
    // De la place se libère : la quête se termine toute seule.
    call(
        &mut e.world,
        "inventory.take",
        json!({"entity": p.0, "item": "bois", "count": 10}),
    )
    .unwrap();
    e.run_ticks(20);
    let log: QuestLog = read(&mut e.world, p);
    assert!(log.is_done("chasse"));
    assert_eq!(coins(&mut e.world, p), 7);
    assert_eq!(count(&mut e.world, p, "bois"), 25);
    assert!(audit(&mut e.world).is_clean());
}

fn raid(e: &mut Engine) -> (EntityId, EntityId, EntityId, EntityId, EntityId) {
    let a = player(e, 0);
    let b = player(e, 0);
    let w = &mut e.world;
    for p in [a, b] {
        call(w, "mmo.set_class", json!({"entity": p.0, "class": "tank"})).unwrap();
    }
    let party = call(w, "party.create", json!({"leader": a.0})).unwrap()["party"]
        .as_u64()
        .unwrap();
    call(w, "party.join", json!({"entity": b.0, "party": party})).unwrap();
    let inside = call(
        w,
        "dungeon.enter",
        json!({"party": party, "dungeon": "cave"}),
    )
    .unwrap();
    let instance = inside["instance"].as_u64().unwrap();
    let rat = inside["monsters"][0].as_u64().unwrap();
    (a, b, EntityId(party), EntityId(instance), EntityId(rat))
}

#[test]
fn a_dungeon_ends_even_if_a_member_disconnected() {
    let mut e = engine();
    let (a, b, party, instance, rat) = raid(&mut e);
    delete(&mut e, a);
    call(
        &mut e.world,
        "mmo.attack",
        json!({"entity": b.0, "target": rat.0}),
    )
    .unwrap();
    let inst: DungeonInstance = read(&mut e.world, instance);
    assert_eq!(inst.state, "completed");
    assert_eq!(coins(&mut e.world, b), 5);
    // Le survivant repart : le groupe oublie le chef parti.
    call(&mut e.world, "dungeon.leave", json!({"entity": b.0})).unwrap();
    call(
        &mut e.world,
        "dungeon.enter",
        json!({"party": party.0, "dungeon": "cave"}),
    )
    .unwrap();
    let p: Party = read(&mut e.world, party);
    assert_eq!((p.leader, p.members), (b.0, vec![b.0]));
}

#[test]
fn a_wipe_restarts_even_if_a_member_disconnected() {
    let mut e = engine();
    let (a, b, _, instance, rat) = raid(&mut e);
    // Le rat ne riposte que s'il survit : on lui donne assez de vie.
    Command::SetComponent {
        id: rat,
        name: "Monster".into(),
        value: json!({"kind": "rat", "instance": instance.0, "health": 1000.0, "timer": 0.1}),
    }
    .apply(&mut e.world, &e.registry)
    .unwrap();
    call(
        &mut e.world,
        "mmo.attack",
        json!({"entity": b.0, "target": rat.0}),
    )
    .unwrap();
    delete(&mut e, a);
    e.run_ticks(10);
    let inst: DungeonInstance = read(&mut e.world, instance);
    assert_eq!((inst.wipes, inst.state.as_str()), (1, "running"));
    let c: Combatant = read(&mut e.world, b);
    assert!(c.health > 0.0, "relevé après l'échec");
}

#[test]
fn a_dead_medic_cannot_revive_himself() {
    let mut e = engine();
    let m = create(
        &mut e,
        json!({"Vitals": {"dead": true, "health": 0.0}, "Job": {"job": "medecin", "next_pay": 60.0}}),
    );
    let args = json!({"medic": m.0, "target": m.0});
    assert!(call(&mut e.world, "medic.revive", args).is_err());
    assert!(read::<Vitals>(&mut e.world, m).dead);
}

#[test]
fn changing_the_day_length_keeps_the_hour() {
    let mut e = engine();
    let w = &mut e.world;
    call(w, "survival.set_time", json!({"hour": 18.0})).unwrap();
    let t = call(w, "survival.set_time", json!({"day_length": 60.0})).unwrap();
    let hour = t["hour"].as_f64().unwrap();
    assert!((hour - 18.0).abs() < 0.01, "{hour}");
}

#[test]
fn a_failed_optional_step_leaves_no_trace() {
    let mut e = engine();
    let p = player(&mut e, 0);
    let registry = e.world.resource::<GameplayRegistry>().0.clone();
    let before = e.world.resource::<GameEvents>().last_seq();
    let mut tx = Tx::new(&mut e.world, "test");
    tx.set(p, Wallet { coins: 3 }).unwrap();
    let step: Result<(), GameplayError> = tx.attempt(|tx| {
        tx.set(p, Wallet { coins: 99 })?;
        tx.emit("perdu", json!({}));
        Err(GameplayError::refused("non"))
    });
    assert!(step.is_err());
    assert_eq!(tx.get::<Wallet>(p).unwrap().unwrap().coins, 3);
    tx.finish().apply(&mut e.world, &registry).unwrap();
    assert_eq!(coins(&mut e.world, p), 3);
    assert_eq!(e.world.resource::<GameEvents>().last_seq(), before);
}
