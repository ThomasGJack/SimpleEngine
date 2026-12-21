//! `se_store` — boutique en jeu (phase 62).
//!
//! - [`StoreCatalog`] : catalogue `.sestore` (JSON versionné) : objets, catégories, prix en
//!   monnaie virtuelle, offres limitées, produits en argent réel (décrits mais désactivés).
//! - [`plan_purchase`] / [`purchase`] : décisions du serveur autoritaire, sur le porte-monnaie
//!   et l'inventaire du gameplay (`se_gameplay`, phase 48), sous forme de
//!   [`se_command::Command`] annulables, journalisées et notées au grand livre de l'économie.
//! - [`RealMoneyGate`] : aucun paiement réel sans l'accord de Thomas.

mod catalog;
mod error;
mod purchase;
mod real_money;

pub use catalog::{
    Currency, LimitedOffer, RealMoneySku, STORE_EXTENSION, STORE_VERSION, StoreCatalog, StoreItem,
};
pub use error::StoreError;
pub use purchase::{PurchaseOrder, Receipt, plan_purchase, purchase, unix_now};
pub use real_money::RealMoneyGate;
