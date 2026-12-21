//! Coût en tokens : consommation par appel, tarifs par modèle (TOML), budget d'un agent.
//!
//! Aucun tarif payant n'est appliqué par défaut : les modèles locaux et le faux fournisseur
//! des tests coûtent 0. Les tarifs d'un fournisseur payant s'ajoutent dans `prices.toml`.

use std::collections::BTreeMap;
use std::ops::AddAssign;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::AgentError;

/// Version du format `prices.toml`.
pub const PRICE_TABLE_VERSION: u32 = 1;

/// Tokens consommés (entrée = contexte envoyé, sortie = texte généré).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    /// Tokens envoyés au modèle.
    pub input: u64,
    /// Tokens produits par le modèle.
    pub output: u64,
}

impl TokenUsage {
    /// Total entrée + sortie.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.input + self.output
    }
}

impl AddAssign for TokenUsage {
    fn add_assign(&mut self, rhs: Self) {
        self.input += rhs.input;
        self.output += rhs.output;
    }
}

/// Tarif d'un modèle, en unité monétaire par million de tokens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelPrice {
    /// Prix d'un million de tokens d'entrée.
    pub input_per_million: f64,
    /// Prix d'un million de tokens de sortie.
    pub output_per_million: f64,
}

/// Tarifs par modèle (fichier `prices.toml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PriceTable {
    /// Version du format.
    pub version: u32,
    /// Devise affichée (ex. « USD », « EUR »).
    #[serde(default = "default_currency")]
    pub currency: String,
    /// Tarif par nom de modèle.
    #[serde(default)]
    pub models: BTreeMap<String, ModelPrice>,
}

fn default_currency() -> String {
    "USD".to_owned()
}

impl Default for PriceTable {
    fn default() -> Self {
        let mut models = BTreeMap::new();
        models.insert("local".to_owned(), ModelPrice::default());
        models.insert("fake".to_owned(), ModelPrice::default());
        Self {
            version: PRICE_TABLE_VERSION,
            currency: default_currency(),
            models,
        }
    }
}

impl PriceTable {
    /// Lit un `prices.toml`.
    ///
    /// # Errors
    /// [`AgentError`] si le fichier est illisible ou invalide.
    pub fn load(path: &Path) -> Result<Self, AgentError> {
        let text = std::fs::read_to_string(path).map_err(|e| AgentError::io(path, &e))?;
        Self::from_toml_str(&text).map_err(|e| AgentError::format(path, e))
    }

    /// Lit des tarifs depuis du TOML.
    ///
    /// # Errors
    /// Message lisible si le TOML est invalide.
    pub fn from_toml_str(text: &str) -> Result<Self, String> {
        let table: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        if table.version != PRICE_TABLE_VERSION {
            return Err(format!(
                "version {} non prise en charge (attendue : {PRICE_TABLE_VERSION})",
                table.version
            ));
        }
        Ok(table)
    }

    /// Coût de `usage` avec le modèle `model`. Un modèle absent de la table coûte 0 (local).
    #[must_use]
    pub fn cost(&self, model: &str, usage: TokenUsage) -> f64 {
        self.models.get(model).map_or(0.0, |p| {
            (usage.input as f64 * p.input_per_million + usage.output as f64 * p.output_per_million)
                / 1_000_000.0
        })
    }
}

/// Limites d'un agent : au-delà, il s'arrête proprement.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    /// Tokens au plus (entrée + sortie).
    #[serde(default)]
    pub max_tokens: Option<u64>,
    /// Coût au plus, dans la devise de la table.
    #[serde(default)]
    pub max_cost: Option<f64>,
}

impl Budget {
    /// Explique le dépassement, ou `None` si le budget tient.
    #[must_use]
    pub fn exceeded(&self, usage: TokenUsage, cost: f64) -> Option<String> {
        if let Some(max) = self.max_tokens
            && usage.total() > max
        {
            return Some(format!("{} tokens consommés, limite {max}", usage.total()));
        }
        if let Some(max) = self.max_cost
            && cost > max
        {
            return Some(format!("coût {cost:.4}, limite {max:.4}"));
        }
        None
    }
}

/// Estimation grossière du nombre de tokens d'un texte (≈ 4 caractères par token), pour
/// les fournisseurs qui ne renvoient pas leur consommation.
#[must_use]
pub fn estimate_tokens(text: &str) -> u64 {
    (text.chars().count() as u64).div_ceil(4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cost_and_budget() {
        let table = PriceTable::from_toml_str(
            "version = 1\ncurrency = \"EUR\"\n[models.cher]\ninput_per_million = 3.0\noutput_per_million = 15.0\n",
        )
        .unwrap();
        let usage = TokenUsage {
            input: 1_000_000,
            output: 100_000,
        };
        assert!((table.cost("cher", usage) - 4.5).abs() < 1e-9);
        assert!(table.cost("local", usage).abs() < f64::EPSILON);
        let budget = Budget {
            max_tokens: Some(1000),
            max_cost: None,
        };
        assert!(budget.exceeded(usage, 0.0).unwrap().contains("limite 1000"));
        assert_eq!(estimate_tokens("abcdefgh"), 2);
        assert!(PriceTable::from_toml_str("version = 9").is_err());
    }
}
