//! Catalogue de la boutique : fichier `.sestore` (JSON versionné).
//!
//! ```json
//! {
//!   "version": 1,
//!   "currency": { "id": "gold", "name": "pièces d'or" },
//!   "items": [
//!     { "id": "chapeau", "name": "Chapeau rouge", "category": "cosmétiques", "price": 50 },
//!     { "id": "pack_noel", "name": "Pack de Noël", "category": "offres", "price": 120,
//!       "limited": { "until": 1798761600, "max_per_player": 1 } },
//!     { "id": "pack_or", "name": "1000 pièces", "category": "monnaie",
//!       "real_money": { "sku": "gold_1000", "price_cents": 499, "currency": "EUR" } }
//!   ]
//! }
//! ```
//!
//! Un objet `real_money` sans `price` n'est vendable qu'en argent réel : c'est **désactivé**
//! (voir [`crate::RealMoneyGate`]).

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{StoreError, io_err};

/// Version actuelle du format `.sestore`.
pub const STORE_VERSION: u32 = 1;
/// Extension des catalogues.
pub const STORE_EXTENSION: &str = "sestore";

/// Monnaie virtuelle du jeu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Currency {
    /// Identifiant court (ex. « gold »).
    pub id: String,
    /// Nom affiché (ex. « pièces d'or »).
    pub name: String,
}

impl Default for Currency {
    fn default() -> Self {
        Self {
            id: "gold".into(),
            name: "pièces".into(),
        }
    }
}

/// Offre limitée dans le temps et/ou en quantité par joueur.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LimitedOffer {
    /// Début (secondes Unix), inclus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<u64>,
    /// Fin (secondes Unix), exclue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
    /// Nombre maximal possédé par joueur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_per_player: Option<u32>,
}

/// Produit en argent réel (présent dans le format, **désactivé**).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealMoneySku {
    /// SKU de la plateforme (Steam MicroTxn, etc.).
    pub sku: String,
    /// Prix en centimes.
    pub price_cents: u32,
    /// Devise ISO 4217 (ex. « EUR »).
    pub currency: String,
}

/// Objet vendu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoreItem {
    /// Identifiant unique (minuscules, chiffres, `_`, `-`).
    pub id: String,
    /// Nom affiché.
    pub name: String,
    /// Catégorie (onglet de la boutique).
    #[serde(default)]
    pub category: String,
    /// Description courte.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Prix en monnaie virtuelle ; absent = pas vendable en monnaie virtuelle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<u64>,
    /// Offre limitée.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limited: Option<LimitedOffer>,
    /// Produit en argent réel (désactivé).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub real_money: Option<RealMoneySku>,
    /// Icône (chemin relatif aux assets).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

impl StoreItem {
    /// Objet simple vendu `price` en monnaie virtuelle.
    #[must_use]
    pub fn new(id: &str, name: &str, category: &str, price: u64) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            category: category.into(),
            description: String::new(),
            price: Some(price),
            limited: None,
            real_money: None,
            icon: None,
        }
    }

    /// Raison pour laquelle l'offre est fermée à l'instant `now` (secondes Unix).
    #[must_use]
    pub fn closed_reason(&self, now: u64) -> Option<String> {
        let limited = self.limited.as_ref()?;
        if let Some(from) = limited.from
            && now < from
        {
            return Some(format!("ouvre dans {} s (à {from})", from - now));
        }
        if let Some(until) = limited.until
            && now >= until
        {
            return Some(format!("terminée depuis {} s (fin à {until})", now - until));
        }
        None
    }
}

/// Catalogue complet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoreCatalog {
    /// Version du format ([`STORE_VERSION`]).
    pub version: u32,
    /// Monnaie virtuelle.
    #[serde(default)]
    pub currency: Currency,
    /// Objets, dans l'ordre d'affichage.
    #[serde(default)]
    pub items: Vec<StoreItem>,
}

impl Default for StoreCatalog {
    fn default() -> Self {
        Self {
            version: STORE_VERSION,
            currency: Currency::default(),
            items: Vec::new(),
        }
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

impl StoreCatalog {
    /// Lit et valide un texte `.sestore`.
    ///
    /// # Errors
    /// JSON invalide, version non gérée, identifiant en double ou invalide.
    pub fn from_json(text: &str, origin: &str) -> Result<Self, StoreError> {
        let catalog: Self = serde_json::from_str(text).map_err(|e| StoreError::Catalog {
            path: origin.into(),
            reason: e.to_string(),
        })?;
        catalog.validate(origin)?;
        Ok(catalog)
    }

    /// Charge un fichier `.sestore`.
    ///
    /// # Errors
    /// Fichier illisible ou invalide.
    pub fn load(path: &Path) -> Result<Self, StoreError> {
        let text = std::fs::read_to_string(path).map_err(|e| io_err(path, &e))?;
        Self::from_json(&text, &path.display().to_string())
    }

    /// Charge le catalogue, ou un catalogue vide si le fichier n'existe pas encore.
    ///
    /// # Errors
    /// Fichier présent mais invalide.
    pub fn load_or_default(path: &Path) -> Result<Self, StoreError> {
        if path.exists() {
            Self::load(path)
        } else {
            Ok(Self::default())
        }
    }

    /// Texte JSON indenté (sortie déterministe).
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default() + "\n"
    }

    /// Vérifie le catalogue.
    ///
    /// # Errors
    /// [`StoreError::Catalog`] avec le premier problème trouvé.
    pub fn validate(&self, origin: &str) -> Result<(), StoreError> {
        let bad = |reason: String| StoreError::Catalog {
            path: origin.into(),
            reason,
        };
        if self.version != STORE_VERSION {
            return Err(bad(format!(
                "version {} non gérée (version attendue : {STORE_VERSION})",
                self.version
            )));
        }
        let mut seen = BTreeSet::new();
        for item in &self.items {
            if !valid_id(&item.id) {
                return Err(bad(format!(
                    "identifiant « {} » invalide (minuscules, chiffres, « _ », « - »)",
                    item.id
                )));
            }
            if !seen.insert(item.id.as_str()) {
                return Err(bad(format!("objet « {} » en double", item.id)));
            }
            if item.price.is_none() && item.real_money.is_none() {
                return Err(bad(format!(
                    "objet « {} » sans prix : donner « price » (monnaie virtuelle) ou « real_money »",
                    item.id
                )));
            }
        }
        Ok(())
    }

    /// Objet par identifiant.
    ///
    /// # Errors
    /// [`StoreError::UnknownItem`] avec la liste des objets existants.
    pub fn item(&self, id: &str) -> Result<&StoreItem, StoreError> {
        self.items
            .iter()
            .find(|i| i.id == id)
            .ok_or_else(|| StoreError::UnknownItem {
                item: id.into(),
                existing: self.ids(),
            })
    }

    /// Identifiants séparés par des virgules (« aucun » si vide).
    #[must_use]
    pub fn ids(&self) -> String {
        if self.items.is_empty() {
            "aucun".into()
        } else {
            self.items
                .iter()
                .map(|i| i.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        }
    }

    /// Catégories distinctes, dans l'ordre d'apparition.
    #[must_use]
    pub fn categories(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for item in &self.items {
            if !out.contains(&item.category) {
                out.push(item.category.clone());
            }
        }
        out
    }

    /// Ajoute ou remplace un objet. Renvoie `true` s'il remplaçait un objet existant.
    ///
    /// # Errors
    /// Objet invalide (le catalogue n'est pas modifié).
    pub fn upsert(&mut self, item: StoreItem) -> Result<bool, StoreError> {
        let mut next = self.clone();
        let replaced = if let Some(slot) = next.items.iter_mut().find(|i| i.id == item.id) {
            *slot = item;
            true
        } else {
            next.items.push(item);
            false
        };
        next.validate("catalogue")?;
        *self = next;
        Ok(replaced)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_errors() {
        let mut c = StoreCatalog::default();
        c.upsert(StoreItem::new("chapeau", "Chapeau", "cosmétiques", 50))
            .unwrap();
        let back = StoreCatalog::from_json(&c.to_json(), "x.sestore").unwrap();
        assert_eq!(back, c);
        let err = c.item("epee").unwrap_err().to_string();
        assert!(err.contains("epee") && err.contains("chapeau"), "{err}");
        let err = StoreCatalog::from_json(r#"{"version": 9}"#, "x.sestore")
            .unwrap_err()
            .to_string();
        assert!(err.contains("version 9"), "{err}");
        assert!(c.upsert(StoreItem::new("Bad Id", "x", "", 1)).is_err());
        assert_eq!(c.items.len(), 1);
    }

    #[test]
    fn limited_window() {
        let mut item = StoreItem::new("noel", "Noël", "offres", 10);
        item.limited = Some(LimitedOffer {
            from: Some(100),
            until: Some(200),
            max_per_player: None,
        });
        assert!(item.closed_reason(50).unwrap().contains("ouvre"));
        assert!(item.closed_reason(150).is_none());
        assert!(item.closed_reason(250).unwrap().contains("terminée"));
    }
}
