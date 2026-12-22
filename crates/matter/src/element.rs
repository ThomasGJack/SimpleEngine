use std::collections::BTreeMap;

use serde::Serialize;

use crate::{Property, Quantity};

/// État à 25 °C et pression normale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Solide.
    Solid,
    /// Liquide.
    Liquid,
    /// Gaz.
    Gas,
    /// Jamais observé en quantité suffisante.
    Unknown,
}

impl State {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "solid" => Self::Solid,
            "liquid" => Self::Liquid,
            "gas" => Self::Gas,
            "unknown" => Self::Unknown,
            _ => return None,
        })
    }

    /// Nom affiché.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Solid => "solide",
            Self::Liquid => "liquide",
            Self::Gas => "gaz",
            Self::Unknown => "inconnu",
        }
    }
}

/// Élément du tableau périodique.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Element {
    /// Numéro atomique, de 1 à 118.
    pub number: u8,
    /// Symbole.
    pub symbol: String,
    /// Identifiant (nom anglais en minuscules).
    pub id: String,
    /// Nom français.
    pub name_fr: String,
    /// Nom anglais.
    pub name_en: String,
    /// Période (ligne du tableau).
    pub period: u8,
    /// Groupe (colonne), absent pour les lanthanides et actinides.
    pub group: Option<u8>,
    /// État à 25 °C.
    pub state: State,
    /// Aucun isotope stable.
    pub radioactive: bool,
    /// Spectre optique mesuré.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spectrum: Option<String>,
    /// Grandeurs mesurées. Une propriété absente est inconnue.
    #[serde(skip)]
    pub properties: BTreeMap<Property, Quantity>,
}

impl Element {
    /// Grandeur mesurée, ou `None` si elle est inconnue.
    #[must_use]
    pub fn get(&self, property: Property) -> Option<&Quantity> {
        self.properties.get(&property)
    }
}
