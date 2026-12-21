//! Paiements en argent réel : **désactivés**.
//!
//! Le format `.sestore` sait décrire un produit payant (SKU, prix en centimes, devise) pour
//! préparer la boutique, mais aucun paiement réel ne peut partir : toute demande renvoie
//! [`StoreError::RealMoneyDisabled`]. L'activation (Steam MicroTxn, clés de paiement)
//! demande l'accord explicite de Thomas et une phase dédiée.

use crate::catalog::StoreCatalog;
use crate::error::StoreError;

/// Porte des paiements réels. Toujours fermée dans cette version.
#[derive(Debug, Default, Clone, Copy)]
pub struct RealMoneyGate;

impl RealMoneyGate {
    /// `false` : aucun paiement réel n'est possible.
    #[must_use]
    pub const fn enabled(self) -> bool {
        false
    }

    /// Demande d'achat en argent réel (Steam MicroTxn plus tard). Toujours refusée.
    ///
    /// # Errors
    /// [`StoreError::UnknownItem`] si l'objet n'existe pas, sinon
    /// [`StoreError::RealMoneyDisabled`].
    pub fn start_purchase(self, catalog: &StoreCatalog, item: &str) -> Result<(), StoreError> {
        let entry = catalog.item(item)?;
        let sku = entry
            .real_money
            .as_ref()
            .map_or_else(|| "aucun".to_owned(), |r| r.sku.clone());
        Err(StoreError::RealMoneyDisabled {
            item: item.into(),
            sku,
        })
    }
}
