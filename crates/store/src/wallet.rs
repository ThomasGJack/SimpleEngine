//! Composants ECS de la boutique : solde (`Wallet`) et objets possédés (`Inventory`).
//!
//! L'état vit dans l'ECS (règle d'or n° 1) : les scripts et l'IA les lisent comme
//! n'importe quel composant, et le serveur est le seul à les modifier.

use std::collections::BTreeMap;

use bevy_ecs::prelude::Component;
use se_ecs::{ComponentRegistry, EcsError};
use serde::{Deserialize, Serialize};

/// Nom du composant solde dans le registre.
pub const WALLET_COMPONENT: &str = "Wallet";
/// Nom du composant inventaire dans le registre.
pub const INVENTORY_COMPONENT: &str = "Inventory";

/// Solde en monnaie virtuelle.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wallet {
    /// Solde actuel.
    pub balance: u64,
}

/// Objets possédés : identifiant → quantité.
#[derive(Component, Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inventory {
    /// Quantité par objet.
    #[serde(default)]
    pub items: BTreeMap<String, u32>,
}

impl Inventory {
    /// Quantité possédée.
    #[must_use]
    pub fn count(&self, item: &str) -> u32 {
        self.items.get(item).copied().unwrap_or(0)
    }
}

/// Enregistre `Wallet` et `Inventory` (sans erreur s'ils le sont déjà).
///
/// # Errors
/// Conflit de nom improbable avec un autre type.
pub fn register_store_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if !registry.contains(WALLET_COMPONENT) {
        registry.register::<Wallet>(WALLET_COMPONENT)?;
    }
    if !registry.contains(INVENTORY_COMPONENT) {
        registry.register::<Inventory>(INVENTORY_COMPONENT)?;
    }
    Ok(())
}
