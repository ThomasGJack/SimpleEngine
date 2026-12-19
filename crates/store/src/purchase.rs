//! Achats et crédits en monnaie virtuelle, décidés par le serveur.
//!
//! Chaque opération devient une [`Command`] `Batch` (solde + inventaire) : elle passe par
//! l'historique (annulable, journalisée avec sa source) comme toute modification du monde.
//! Le client n'envoie qu'une demande ; seul le serveur appelle ces fonctions.

use bevy_ecs::world::World;
use se_command::{Command, CommandHistory, CommandSource, EntityId, entity_by_id, existing_ids};
use se_ecs::ComponentRegistry;
use serde::Serialize;
use serde_json::to_value;

use crate::catalog::StoreCatalog;
use crate::error::StoreError;
use crate::wallet::{INVENTORY_COMPONENT, Inventory, WALLET_COMPONENT, Wallet};

/// Demande d'achat : qui, quoi, combien, quand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurchaseOrder {
    /// Acheteur.
    pub buyer: EntityId,
    /// Objet.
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
    /// Prix total.
    pub price: u64,
    /// Solde avant.
    pub balance_before: u64,
    /// Solde après.
    pub balance_after: u64,
    /// Quantité possédée après l'achat.
    pub owned_after: u32,
}

fn find(world: &mut World, id: EntityId) -> Result<bevy_ecs::entity::Entity, StoreError> {
    entity_by_id(world, id).map_err(|_| {
        let ids = existing_ids(world);
        StoreError::Entity(format!(
            "entité {} introuvable ; IDs existants : {}",
            id.0,
            if ids.is_empty() {
                "aucun".to_owned()
            } else {
                ids.iter()
                    .map(|i| i.0.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        ))
    })
}

fn set(id: EntityId, name: &str, value: serde_json::Value) -> Command {
    Command::SetComponent {
        id,
        name: name.into(),
        value,
    }
}

/// Prépare l'achat décrit par `order`.
///
/// # Errors
/// Objet inconnu, offre fermée ou limite atteinte, argent réel seulement, solde insuffisant.
pub fn plan_purchase(
    world: &mut World,
    catalog: &StoreCatalog,
    order: &PurchaseOrder,
) -> Result<(Command, Receipt), StoreError> {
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
    let entity = find(world, id)?;
    let wallet = world.get::<Wallet>(entity).copied().unwrap_or_default();
    let mut inventory = world.get::<Inventory>(entity).cloned().unwrap_or_default();
    let owned = inventory.count(item);
    if let Some(max) = entry.limited.as_ref().and_then(|l| l.max_per_player)
        && owned.saturating_add(quantity) > max
    {
        return Err(StoreError::Unavailable {
            item: item.into(),
            reason: format!("limite de {max} par joueur atteinte (déjà possédé : {owned})"),
        });
    }
    let price = unit
        .checked_mul(u64::from(quantity))
        .ok_or_else(|| StoreError::Invalid("prix total trop grand".into()))?;
    if wallet.balance < price {
        return Err(StoreError::InsufficientFunds {
            balance: wallet.balance,
            price,
            currency: catalog.currency.name.clone(),
        });
    }
    let after = Wallet {
        balance: wallet.balance - price,
    };
    let owned_after = owned.saturating_add(quantity);
    inventory.items.insert(item.into(), owned_after);
    let command = Command::Batch {
        label: format!("achat de {quantity} × « {item} » ({price})"),
        commands: vec![
            set(id, WALLET_COMPONENT, to_value(after).unwrap_or_default()),
            set(
                id,
                INVENTORY_COMPONENT,
                to_value(&inventory).unwrap_or_default(),
            ),
        ],
    };
    let receipt = Receipt {
        entity: id.0,
        item: item.into(),
        quantity,
        price,
        balance_before: wallet.balance,
        balance_after: after.balance,
        owned_after,
    };
    Ok((command, receipt))
}

/// Prépare un crédit (montant positif) ou un débit (négatif) de monnaie virtuelle.
/// Renvoie la commande et le nouveau solde.
///
/// # Errors
/// Entité absente, débit supérieur au solde.
pub fn plan_grant(
    world: &mut World,
    id: EntityId,
    amount: i64,
) -> Result<(Command, u64), StoreError> {
    let entity = find(world, id)?;
    let wallet = world.get::<Wallet>(entity).copied().unwrap_or_default();
    let balance = if amount >= 0 {
        wallet.balance.saturating_add(amount.unsigned_abs())
    } else {
        wallet
            .balance
            .checked_sub(amount.unsigned_abs())
            .ok_or_else(|| {
                StoreError::Invalid(format!(
                    "débit de {} refusé : solde {}",
                    amount.unsigned_abs(),
                    wallet.balance
                ))
            })?
    };
    let command = set(
        id,
        WALLET_COMPONENT,
        to_value(Wallet { balance }).unwrap_or_default(),
    );
    Ok((command, balance))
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
    let (command, receipt) = plan_purchase(world, catalog, order)?;
    history
        .execute(world, registry, source, command)
        .map_err(|e| StoreError::Entity(e.to_string()))?;
    Ok(receipt)
}

/// Secondes Unix actuelles.
#[must_use]
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
