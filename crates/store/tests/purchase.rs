//! Validation phase 62 (boutique) : achat refusé puis accepté, annulation, offre limitée,
//! argent réel désactivé.

#![allow(clippy::unwrap_used)]

use se_command::{CommandHistory, CommandSource, EntityId, assign_ids};
use se_ecs::ComponentRegistry;
use se_store::{
    Inventory, LimitedOffer, PurchaseOrder, RealMoneyGate, RealMoneySku, StoreCatalog, StoreItem,
    Wallet, plan_grant, purchase, register_store_components,
};

fn setup() -> (
    bevy_ecs::world::World,
    ComponentRegistry,
    CommandHistory,
    EntityId,
) {
    let mut registry = ComponentRegistry::with_base_components();
    register_store_components(&mut registry).unwrap();
    register_store_components(&mut registry).unwrap(); // idempotent
    let mut world = bevy_ecs::world::World::new();
    world.spawn(Wallet { balance: 30 });
    assign_ids(&mut world, &registry);
    (world, registry, CommandHistory::default(), EntityId(1))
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

fn wallet(world: &mut bevy_ecs::world::World) -> u64 {
    world.query::<&Wallet>().single(world).unwrap().balance
}

#[test]
fn refused_then_accepted_then_undone() {
    let (mut world, registry, mut history, id) = setup();
    let catalog = catalog();
    let src = || CommandSource::Engine;
    let order = PurchaseOrder {
        now: 1_000,
        ..PurchaseOrder::new(id, "chapeau", 1)
    };

    let err = purchase(&mut world, &registry, &mut history, src(), &catalog, &order)
        .unwrap_err()
        .to_string();
    assert!(err.contains("solde 30") && err.contains("prix 50"), "{err}");
    assert_eq!(history.undo_len(), 0);

    let (grant, balance) = plan_grant(&mut world, id, 40).unwrap();
    assert_eq!(balance, 70);
    history
        .execute(&mut world, &registry, src(), grant)
        .unwrap();

    let receipt = purchase(&mut world, &registry, &mut history, src(), &catalog, &order).unwrap();
    assert_eq!((receipt.balance_before, receipt.balance_after), (70, 20));
    assert_eq!(wallet(&mut world), 20);
    let inv = world.query::<&Inventory>().single(&world).unwrap().clone();
    assert_eq!(inv.count("chapeau"), 1);

    // Annulation : solde et inventaire reviennent d'un bloc.
    history
        .undo(&mut world, &registry, CommandSource::Engine)
        .unwrap();
    assert_eq!(wallet(&mut world), 70);
    assert_eq!(world.query::<&Inventory>().iter(&world).count(), 0);
    assert!(
        history
            .journal
            .entries()
            .any(|e| format!("{:?}", e.command).contains("chapeau"))
    );
}

#[test]
fn limited_offer_and_real_money() {
    let (mut world, registry, mut history, id) = setup();
    let catalog = catalog();
    let order = PurchaseOrder {
        now: 1_000,
        ..PurchaseOrder::new(id, "noel", 1)
    };
    purchase(
        &mut world,
        &registry,
        &mut history,
        CommandSource::Engine,
        &catalog,
        &order,
    )
    .unwrap();
    let err = purchase(
        &mut world,
        &registry,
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
        &mut world,
        &registry,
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
        &mut world,
        &registry,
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
        &mut world,
        &registry,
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
