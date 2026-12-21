//! Validation phase 62 (boutique) : achat refusé puis accepté, annulation, offre limitée,
//! argent réel désactivé.

#![allow(clippy::unwrap_used)]

use se_command::{CommandHistory, CommandSource, EntityId, assign_ids};
use se_core::Engine;
use se_gameplay::{GameplayConfig, Inventory, Tx, Wallet, add_coins, audit, install, note_created};
use se_store::{
    LimitedOffer, PurchaseOrder, RealMoneyGate, RealMoneySku, StoreCatalog, StoreItem, purchase,
};
use serde_json::json;

/// Moteur avec le gameplay installé : objets « chapeau » et « noel », un joueur à 30 pièces.
fn setup(tag: &str) -> (Engine, CommandHistory, EntityId) {
    let dir = std::env::temp_dir().join(format!("se_store_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("boutique/data")).unwrap();
    std::fs::write(
        dir.join("boutique/data/objets.json"),
        json!({ "version": 1, "items": [{ "id": "chapeau" }, { "id": "noel" }] }).to_string(),
    )
    .unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    let errors = install(&mut engine, GameplayConfig::new(&dir)).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    engine
        .world
        .spawn((Wallet { coins: 0 }, Inventory::new(20)));
    assign_ids(&mut engine.world, &engine.registry);
    grant(&mut engine, EntityId(1), 30);
    (engine, CommandHistory::default(), EntityId(1))
}

/// Crédit noté au grand livre, comme le service `wallet.grant` du gameplay.
fn grant(engine: &mut Engine, id: EntityId, coins: i64) {
    let mut tx = Tx::new(&mut engine.world, "crédit");
    add_coins(&mut tx, id, coins).unwrap();
    note_created(&mut tx, &[], coins.unsigned_abs());
    tx.finish()
        .apply(&mut engine.world, &engine.registry)
        .unwrap();
}

fn catalog() -> StoreCatalog {
    let mut c = StoreCatalog::default();
    c.upsert(StoreItem::new("chapeau", "Chapeau", "cosmétiques", 50))
        .unwrap();
    let mut noel = StoreItem::new("noel", "Pack de Noël", "offres", 5);
    noel.limited = Some(LimitedOffer {
        from: None,
        until: Some(2_000_000_000),
        max_per_player: Some(1),
    });
    c.upsert(noel).unwrap();
    c.upsert(StoreItem {
        price: None,
        real_money: Some(RealMoneySku {
            sku: "gold_1000".into(),
            price_cents: 499,
            currency: "EUR".into(),
        }),
        ..StoreItem::new("pack_or", "1000 pièces", "monnaie", 0)
    })
    .unwrap();
    c
}

fn wallet(world: &mut bevy_ecs::world::World) -> i64 {
    world.query::<&Wallet>().single(world).unwrap().coins
}

fn owned(world: &mut bevy_ecs::world::World, item: &str) -> u64 {
    world
        .query::<&Inventory>()
        .single(world)
        .unwrap()
        .count(item)
}

#[test]
fn refused_then_accepted_then_undone() {
    let (mut engine, mut history, id) = setup("achat");
    let catalog = catalog();
    let src = || CommandSource::Engine;
    let order = PurchaseOrder {
        now: 1_000,
        ..PurchaseOrder::new(id, "chapeau", 1)
    };

    let err = purchase(
        &mut engine.world,
        &engine.registry,
        &mut history,
        src(),
        &catalog,
        &order,
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("solde 30") && err.contains("prix 50"), "{err}");
    assert_eq!(history.undo_len(), 0);

    // Crédit par le gameplay (même porte-monnaie que les boutiques de PNJ).
    grant(&mut engine, id, 40);
    let Engine {
        world, registry, ..
    } = &mut engine;

    let receipt = purchase(world, registry, &mut history, src(), &catalog, &order).unwrap();
    assert_eq!((receipt.balance_before, receipt.balance_after), (70, 20));
    assert_eq!(wallet(world), 20);
    assert_eq!(owned(world, "chapeau"), 1);
    // Pièces détruites et objet créé sont notés au grand livre : l'audit reste exact.
    let report = audit(world);
    assert!(report.is_clean(), "{report:?}");

    // Annulation : solde et inventaire reviennent d'un bloc.
    history
        .undo(world, registry, CommandSource::Engine)
        .unwrap();
    assert_eq!(wallet(world), 70);
    assert_eq!(owned(world, "chapeau"), 0);
    assert!(
        history
            .journal
            .entries()
            .any(|e| format!("{:?}", e.command).contains("chapeau"))
    );
}

#[test]
fn limited_offer_and_real_money() {
    let (mut engine, mut history, id) = setup("limite");
    let Engine {
        world, registry, ..
    } = &mut engine;
    let catalog = catalog();
    let order = PurchaseOrder {
        now: 1_000,
        ..PurchaseOrder::new(id, "noel", 1)
    };
    purchase(
        world,
        registry,
        &mut history,
        CommandSource::Engine,
        &catalog,
        &order,
    )
    .unwrap();
    let err = purchase(
        world,
        registry,
        &mut history,
        CommandSource::Engine,
        &catalog,
        &order,
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("limite de 1"), "{err}");
    let late = PurchaseOrder {
        now: 2_000_000_001,
        ..order
    };
    let err = purchase(
        world,
        registry,
        &mut history,
        CommandSource::Engine,
        &catalog,
        &late,
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("terminée"), "{err}");

    let gold = PurchaseOrder::new(id, "pack_or", 1);
    let err = purchase(
        world,
        registry,
        &mut history,
        CommandSource::Engine,
        &catalog,
        &gold,
    )
    .unwrap_err()
    .to_string();
    assert!(
        err.contains("non activé") && err.contains("Thomas"),
        "{err}"
    );
    assert!(!RealMoneyGate.enabled());
    assert!(RealMoneyGate.start_purchase(&catalog, "pack_or").is_err());
    let err = purchase(
        world,
        registry,
        &mut history,
        CommandSource::Engine,
        &catalog,
        &PurchaseOrder::new(EntityId(99), "chapeau", 1),
    )
    .unwrap_err()
    .to_string();
    assert!(
        err.contains("99") && err.contains("IDs existants : 1"),
        "{err}"
    );
}
