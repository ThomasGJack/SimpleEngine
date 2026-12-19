//! `se_store` — boutique en jeu (phase 62).
//!
//! - [`StoreCatalog`] : catalogue `.sestore` (JSON versionné) : objets, catégories, prix en
//!   monnaie virtuelle, offres limitées, produits en argent réel (décrits mais désactivés).
//! - [`Wallet`] / [`Inventory`] : composants ECS (état dans l'ECS, jamais dans Luau).
//! - [`plan_purchase`] / [`plan_grant`] / [`purchase`] : décisions du serveur autoritaire,
//!   sous forme de [`se_command::Command`] annulables et journalisées.
//! - [`RealMoneyGate`] : aucun paiement réel sans l'accord de Thomas.

mod catalog;
mod error;
mod purchase;
mod real_money;
mod wallet;

pub use catalog::{
    Currency, LimitedOffer, RealMoneySku, STORE_EXTENSION, STORE_VERSION, StoreCatalog, StoreItem,
};
pub use error::StoreError;
pub use purchase::{PurchaseOrder, Receipt, plan_grant, plan_purchase, purchase, unix_now};
pub use real_money::RealMoneyGate;
pub use wallet::{
    INVENTORY_COMPONENT, Inventory, WALLET_COMPONENT, Wallet, register_store_components,
};
