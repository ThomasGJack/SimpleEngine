//! Validation phase 48 : 1000 bots échangent pendant une heure de jeu (72 000 ticks à 20 Hz)
//! sans aucune duplication d'objet ni de pièce.
//!
//! Chaque tick, des bots tirés au hasard (graine fixe) récoltent, mangent, fabriquent,
//! achètent et revendent aux boutiques, se paient et échangent entre eux ; d'autres tentent
//! des actions invalides (vendre ce qu'ils n'ont pas, payer sans argent, échanger avec
//! eux-mêmes, revendre deux fois le même objet dans le même tick). Toutes les 5 minutes de
//! jeu, l'audit compare le contenu du monde au grand livre.
//!
//! `SE_BOTS_REPORT=fichier.json` écrit la courbe des audits (pour la capture d'écran).

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::Instant;

use bevy_ecs::world::World;
use se_command::{Command, EntityId};
use se_core::Engine;
use se_gameplay::{GameplayConfig, GameplayRegistry, Rng, audit, call_direct, install};
use serde_json::{Value, json};

const BOTS: u64 = 1000;
const TICKS: u64 = 72_000;
const ACTIONS_PER_TICK: usize = 12;
const AUDIT_EVERY: u64 = 6_000;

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

#[derive(bevy_ecs::resource::Resource)]
struct Sim {
    rng: Rng,
    bots: Vec<EntityId>,
    shops: Vec<EntityId>,
    oven: EntityId,
    bench: EntityId,
    ok: u64,
    refused: u64,
    invalid_accepted: u64,
}

const RAW: &[&str] = &[
    "bois",
    "pierre",
    "minerai_fer",
    "ble",
    "pomme",
    "eau",
    "viande_crue",
    "cuir",
];
const RECIPES: &[&str] = &[
    "planches",
    "coffre",
    "farine",
    "viande_cuite",
    "bandage",
    "lingot_fer",
    "pain",
    "hache",
];

fn call(world: &mut World, name: &str, args: Value) -> bool {
    let registry = world.resource::<GameplayRegistry>().0.clone();
    call_direct(world, &registry, name, &args).is_ok()
}

fn random_held(world: &mut World, bot: EntityId) -> Option<(String, u64)> {
    let e = se_gameplay::find_entity(world, bot)?;
    let inv = world.get::<se_gameplay::Inventory>(e)?;
    let first = inv.totals().into_iter().next()?;
    Some(first)
}

fn bots_system(world: &mut World) {
    let mut sim = world.remove_resource::<Sim>().unwrap();
    for _ in 0..ACTIONS_PER_TICK {
        let a = sim.bots[sim.rng.below(BOTS) as usize];
        let b = sim.bots[sim.rng.below(BOTS) as usize];
        let shop = sim.shops[sim.rng.below(sim.shops.len() as u64) as usize];
        let roll = sim.rng.below(100);
        let done = match roll {
            // Récolte : des objets apparaissent (notés au grand livre).
            0..=17 => {
                let item = RAW[sim.rng.below(RAW.len() as u64) as usize];
                call(
                    world,
                    "inventory.give",
                    json!({ "entity": a.0, "item": item, "count": 1 + sim.rng.below(3) }),
                )
            }
            // Consommation.
            18..=25 => match random_held(world, a) {
                Some((item, _)) => call(
                    world,
                    "inventory.take",
                    json!({ "entity": a.0, "item": item, "count": 1 }),
                ),
                None => false,
            },
            // Fabrication (certaines recettes demandent un poste).
            26..=37 => {
                let recipe = RECIPES[sim.rng.below(RECIPES.len() as u64) as usize];
                let station = match recipe {
                    "lingot_fer" | "pain" => Some(sim.oven.0),
                    "hache" => Some(sim.bench.0),
                    _ => None,
                };
                call(
                    world,
                    "craft.start",
                    json!({ "entity": a.0, "recipe": recipe, "station": station }),
                )
            }
            // Boutiques.
            38..=49 => {
                let item = [
                    "pain",
                    "pomme",
                    "eau",
                    "bois",
                    "planche",
                    "bandage",
                    "minerai_fer",
                    "lingot_fer",
                ][sim.rng.below(8) as usize];
                call(
                    world,
                    "shop.buy",
                    json!({ "buyer": a.0, "shop": shop.0, "item": item, "count": 1 + sim.rng.below(2) }),
                )
            }
            50..=61 => match random_held(world, a) {
                Some((item, _)) => call(
                    world,
                    "shop.sell",
                    json!({ "seller": a.0, "shop": shop.0, "item": item, "count": 1 }),
                ),
                None => false,
            },
            // Paiement entre joueurs.
            62..=67 => call(
                world,
                "wallet.pay",
                json!({ "from": a.0, "to": b.0, "coins": 1 + sim.rng.below(20) }),
            ),
            // Échange objet contre pièces ou troc.
            68..=89 => {
                let ga = random_held(world, a);
                let gb = random_held(world, b);
                match (ga, gb) {
                    (Some((ia, _)), Some((ib, _))) if sim.rng.chance(0.5) => call(
                        world,
                        "trade.exchange",
                        json!({
                            "a": a.0, "b": b.0,
                            "a_items": [{ "item": ia, "count": 1 }],
                            "b_items": [{ "item": ib, "count": 1 }],
                        }),
                    ),
                    (Some((ia, n)), _) => call(
                        world,
                        "trade.exchange",
                        json!({
                            "a": a.0, "b": b.0,
                            "a_items": [{ "item": ia, "count": 1 + sim.rng.below(n.max(1)) }],
                            "b_coins": 1 + sim.rng.below(15),
                        }),
                    ),
                    _ => false,
                }
            }
            // Tentatives de triche : elles doivent toutes échouer sans rien changer.
            _ => {
                let cheats = [
                    call(
                        world,
                        "trade.exchange",
                        json!({ "a": a.0, "b": a.0, "a_items": [{ "item": "bois", "count": 1 }] }),
                    ),
                    call(
                        world,
                        "shop.sell",
                        json!({ "seller": a.0, "shop": shop.0, "item": "hache", "count": 999_999 }),
                    ),
                    call(
                        world,
                        "wallet.pay",
                        json!({ "from": a.0, "to": b.0, "coins": 10_000_000 }),
                    ),
                    call(
                        world,
                        "trade.exchange",
                        json!({ "a": a.0, "b": b.0, "a_coins": -50 }),
                    ),
                    call(
                        world,
                        "inventory.give",
                        json!({ "entity": a.0, "item": "objet_inexistant" }),
                    ),
                ];
                // Revendre deux fois le même dernier objet dans le même tick.
                let mut double = false;
                if let Some((item, n)) = random_held(world, a)
                    && n == 1
                {
                    let first = call(
                        world,
                        "shop.sell",
                        json!({ "seller": a.0, "shop": shop.0, "item": item, "count": 1 }),
                    );
                    let second = call(
                        world,
                        "shop.sell",
                        json!({ "seller": a.0, "shop": shop.0, "item": item, "count": 1 }),
                    );
                    double = first && second;
                }
                sim.invalid_accepted +=
                    cheats.iter().filter(|c| **c).count() as u64 + u64::from(double);
                false
            }
        };
        if done {
            sim.ok += 1;
        } else {
            sim.refused += 1;
        }
    }
    world.insert_resource(sim);
}

#[test]
fn mille_bots_une_heure_sans_duplication() {
    let mut engine = Engine::new(20.0).unwrap();
    let errors = install(&mut engine, GameplayConfig::new(data_root())).unwrap();
    assert!(errors.is_empty(), "{errors:?}");

    let mut bots = Vec::new();
    for i in 0..BOTS {
        let x = (i % 40) as f32 * 2.0;
        let y = (i / 40) as f32 * 2.0;
        bots.push(create(
            &mut engine,
            json!({
                "Name": format!("bot_{i}"),
                "Transform": { "translation": [x, y] },
                "Inventory": { "capacity": 16 },
            }),
        ));
    }
    // Argent de départ : créé (et noté au grand livre) par wallet.grant.
    for &b in &bots {
        assert!(call(
            &mut engine.world,
            "wallet.grant",
            json!({ "entity": b.0, "coins": 100 })
        ));
    }
    let mut shops = Vec::new();
    for (i, template) in ["bazar", "forgeron", "bazar", "forgeron"]
        .iter()
        .enumerate()
    {
        let id = create(
            &mut engine,
            json!({
                "Name": format!("marchand_{i}"),
                "Transform": { "translation": [-5.0, i as f32 * 5.0] },
                "Inventory": { "capacity": 4 },
            }),
        );
        assert!(call(
            &mut engine.world,
            "shop.open",
            json!({ "entity": id.0, "template": template })
        ));
        shops.push(id);
    }
    // Les postes de travail sont « partout » : pas de Transform, donc pas de contrôle de distance.
    let oven = create(
        &mut engine,
        json!({ "Name": "four", "CraftingStation": { "kind": "four" } }),
    );
    let bench = create(
        &mut engine,
        json!({ "Name": "etabli", "CraftingStation": { "kind": "etabli" } }),
    );
    let start = audit(&mut engine.world);
    assert!(start.is_clean(), "{start:?}");

    engine.world.insert_resource(Sim {
        rng: Rng::new(48),
        bots,
        shops,
        oven,
        bench,
        ok: 0,
        refused: 0,
        invalid_accepted: 0,
    });
    engine.add_fixed_systems(bots_system);

    let begin = Instant::now();
    let mut curve = Vec::new();
    let mut done = 0;
    let ticks: u64 = std::env::var("SE_BOTS_TICKS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(TICKS);
    while done < ticks {
        engine.run_ticks(AUDIT_EVERY);
        done += AUDIT_EVERY;
        let report = audit(&mut engine.world);
        let sim = engine.world.resource::<Sim>();
        let total_items: i64 = report.items_held.values().sum();
        println!(
            "{:>3} min : {} échanges, {} actions réussies, {} refusées, {} objets, {} pièces, écarts {:?} / {}",
            done / 1200,
            report.trades,
            sim.ok,
            sim.refused,
            total_items,
            report.coins_held,
            report.item_mismatches,
            report.coin_mismatch
        );
        curve.push(json!({
            "minute": done / 1200,
            "trades": report.trades,
            "ok": sim.ok,
            "refused": sim.refused,
            "items": total_items,
            "coins": report.coins_held,
            "mismatches": report.item_mismatches.len() as i64 + i64::from(report.coin_mismatch != 0),
        }));
        assert!(
            report.is_clean(),
            "duplication détectée à {} min : {report:?}",
            done / 1200
        );
        assert_eq!(
            sim.invalid_accepted, 0,
            "une action de triche a été acceptée"
        );
    }
    let report = audit(&mut engine.world);
    let sim = engine.world.resource::<Sim>();
    println!(
        "1 h de jeu simulée en {:.1} s",
        begin.elapsed().as_secs_f64()
    );
    assert!(
        report.trades > 50_000,
        "trop peu d'échanges : {}",
        report.trades
    );
    assert!(sim.ok > 300_000, "trop peu d'actions réussies : {}", sim.ok);
    if let Ok(path) = std::env::var("SE_BOTS_REPORT") {
        std::fs::write(
            path,
            serde_json::to_string_pretty(&json!({
                "bots": BOTS, "ticks": TICKS, "curve": curve,
                "final": report, "ok": sim.ok, "refused": sim.refused,
            }))
            .unwrap(),
        )
        .unwrap();
    }
}
