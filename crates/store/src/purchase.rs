//! Achats en monnaie virtuelle, décidés par le serveur.
//!
//! La boutique ne garde aucun état à elle : elle débite le porte-monnaie et remplit
//! l'inventaire du gameplay (`se_gameplay::Wallet`, `se_gameplay::Inventory`, phase 48) dans une
//! seule transaction. L'achat est noté au grand livre (pièces détruites, objets créés), donc
//! l'audit de l'économie reste exact, et il devient une [`Command`] `Batch` : annulable avec
//! `undo` et journalisée avec sa source. Le client n'envoie qu'une demande.

use bevy_ecs::world::World;
use se_command::{Command, CommandHistory, CommandSource, EntityId, entity_by_id, existing_ids};
use se_ecs::ComponentRegistry;
use se_gameplay::{GameplayError, ItemStack, Tx, Wallet, add_coins, give, note_destroyed, publish};
use serde::Serialize;
use serde_json::json;

use crate::catalog::StoreCatalog;
use crate::error::StoreError;

/// Demande d'achat : qui, quoi, combien, quand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurchaseOrder {
    /// Acheteur.
    pub buyer: EntityId,
    /// Objet du catalogue (même identifiant que l'objet du gameplay reçu).
    pub item: String,
    /// Quantité (≥ 1).
    pub quantity: u32,
    /// Instant de l'achat (secondes Unix), pour les offres limitées.
    pub now: u64,
}

impl PurchaseOrder {
    /// Achat de `quantity` × `item` par `buyer`, maintenant.
    #[must_use]
    pub fn new(buyer: EntityId, item: &str, quantity: u32) -> Self {
        Self {
            buyer,
            item: item.into(),
            quantity,
            now: unix_now(),
        }
    }
}

/// Reçu d'un achat accepté.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Receipt {
    /// Acheteur.
    pub entity: u64,
    /// Objet acheté.
    pub item: String,
    /// Quantité.
    pub quantity: u32,
    /// Prix total (pièces).
    pub price: i64,
    /// Solde avant.
    pub balance_before: i64,
    /// Solde après.
    pub balance_after: i64,
    /// Quantité possédée après l'achat.
    pub owned_after: u64,
}

fn game_err(err: GameplayError) -> StoreError {
    match err {
        GameplayError::NoEntity { id } => {
            StoreError::Entity(format!("entité {id} introuvable (acheteur)"))
        }
        other => StoreError::Invalid(other.to_string()),
    }
}

/// Prépare l'achat décrit par `order` : renvoie la commande (non exécutée), les événements
/// du gameplay à publier et le reçu.
///
/// # Errors
/// Objet inconnu, offre fermée ou limite atteinte, argent réel seulement, solde insuffisant,
/// objet absent des données du gameplay, inventaire plein.
pub fn plan_purchase(
    world: &mut World,
    catalog: &StoreCatalog,
    order: &PurchaseOrder,
) -> Result<(Command, Vec<se_gameplay::GameEvent>, Receipt), StoreError> {
    let (id, item, quantity, now) = (order.buyer, order.item.as_str(), order.quantity, order.now);
    if quantity == 0 {
        return Err(StoreError::Invalid(
            "quantité 0 refusée (entier ≥ 1 attendu)".into(),
        ));
    }
    let entry = catalog.item(item)?;
    let Some(unit) = entry.price else {
        let sku = entry
            .real_money
            .as_ref()
            .map_or_else(String::new, |r| r.sku.clone());
        return Err(StoreError::RealMoneyDisabled {
            item: item.into(),
            sku,
        });
    };
    if let Some(reason) = entry.closed_reason(now) {
        return Err(StoreError::Unavailable {
            item: item.into(),
            reason,
        });
    }
    let price = unit
        .checked_mul(u64::from(quantity))
        .and_then(|p| i64::try_from(p).ok())
        .ok_or_else(|| StoreError::Invalid("prix total trop grand".into()))?;

    if entity_by_id(world, id).is_err() {
        let ids = existing_ids(world);
        let list = if ids.is_empty() {
            "aucun".to_owned()
        } else {
            ids.iter()
                .map(|i| i.0.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        };
        return Err(StoreError::Entity(format!(
            "acheteur : entité {} introuvable ; IDs existants : {list}",
            id.0
        )));
    }
    let mut tx = Tx::new(world, format!("achat de {quantity} × « {item} » ({price})"));
    tx.check(id).map_err(game_err)?;
    let before = tx.get::<Wallet>(id).map_err(game_err)?.unwrap_or_default();
    let owned = tx
        .get::<se_gameplay::Inventory>(id)
        .map_err(game_err)?
        .map_or(0, |inv| inv.count(item));
    if let Some(max) = entry.limited.as_ref().and_then(|l| l.max_per_player)
        && owned.saturating_add(u64::from(quantity)) > u64::from(max)
    {
        return Err(StoreError::Unavailable {
            item: item.into(),
            reason: format!("limite de {max} par joueur atteinte (déjà possédé : {owned})"),
        });
    }
    if before.coins < price {
        return Err(StoreError::InsufficientFunds {
            balance: before.coins,
            price,
            currency: catalog.currency.name.clone(),
        });
    }
    add_coins(&mut tx, id, -price).map_err(game_err)?;
    note_destroyed(&mut tx, &[], price.unsigned_abs());
    give(&mut tx, id, &[ItemStack::new(item, quantity)]).map_err(game_err)?;
    tx.emit(
        "store_purchase",
        json!({ "entity": id.0, "item": item, "quantity": quantity, "price": price }),
    );
    let (command, events) = tx.finish().into_command();
    let command =
        command.ok_or_else(|| StoreError::Invalid("achat vide (rien à modifier)".into()))?;
    let receipt = Receipt {
        entity: id.0,
        item: item.into(),
        quantity,
        price,
        balance_before: before.coins,
        balance_after: before.coins - price,
        owned_after: owned.saturating_add(u64::from(quantity)),
    };
    Ok((command, events, receipt))
}

/// Achète et exécute la commande dans l'historique (annulable avec `undo`).
///
/// # Errors
/// Comme [`plan_purchase`], plus refus de la commande par le monde.
pub fn purchase(
    world: &mut World,
    registry: &ComponentRegistry,
    history: &mut CommandHistory,
    source: CommandSource,
    catalog: &StoreCatalog,
    order: &PurchaseOrder,
) -> Result<Receipt, StoreError> {
    let (command, events, receipt) = plan_purchase(world, catalog, order)?;
    history
        .execute(world, registry, source, command)
        .map_err(|e| StoreError::Entity(e.to_string()))?;
    publish(world, events);
    Ok(receipt)
}

/// Secondes Unix actuelles.
#[must_use]
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
