//! Compatibilité dans le temps (phase 157).
//!
//! - [`Version`] et [`ENGINE_VERSION`] : version du moteur, inscrite dans chaque projet.
//! - [`Replacements`] : table des écritures remplacées (`data/remplacements.toml`), gardées
//!   pendant une période annoncée. `se_script` et `se_mcp` la lisent pour servir l'ancienne
//!   écriture et avertir.
//! - [`PublicApi`] : photographie de l'API publique d'une version (`api/<version>.json`).
//!   [`breaks`] la compare à l'API courante : un retrait sans remplacement fait échouer la CI.
//! - [`rewrite_luau`] : réécrit les appels dépassés d'un script sans toucher au reste.
//!
//! Règle publique : `docs/compatibilite.md`.

mod replaced;
mod rewrite;
mod surface;
mod version;

pub use replaced::{Kind, Replaced, Replacements};
pub use rewrite::{ManualFix, Rewrite, rewrite_luau};
pub use surface::{McpSurface, PUBLISHED_APIS, PublicApi, breaks, published_apis};
pub use version::{ENGINE_VERSION, Relation, Version, engine_version, relation};

/// Erreurs de lecture des données de compatibilité.
#[derive(Debug, thiserror::Error)]
pub enum CompatError {
    /// Fichier de données illisible.
    #[error("{origin} : {reason}")]
    Data {
        /// Fichier fautif.
        origin: String,
        /// Ce qui ne va pas.
        reason: String,
    },
}
