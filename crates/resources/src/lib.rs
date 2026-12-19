//! `se_resources` — ressources façon FiveM (niveau 1 des mises à jour à chaud).
//!
//! Phase 11. Un jeu est un ensemble de ressources indépendantes :
//!
//! ```text
//! resources/
//!   inventaire/
//!     inventaire.seres      # manifeste TOML (version, scripts globaux, dépendances)
//!     server/*.luau         # jamais envoyés aux clients
//!     client/*.luau         # envoyés aux clients
//!     shared/*.luau         # chargés des deux côtés
//! ```
//!
//! - [`ResourceManifest`] lit et valide un `.seres`.
//! - [`ResourceManager`] découvre les ressources, les démarre dans l'ordre des dépendances,
//!   et les arrête ou redémarre (`restart <ressource>`) sur un [`se_script::ScriptHost`].
//!   Un redémarrage recompile les scripts sans toucher au monde ECS : aucune perte d'état.
//! - Côté serveur, chaque démarrage ou redémarrage produit un [`ResourceBundle`] (scripts
//!   `client/` + `shared/`) à diffuser aux clients ; côté client, [`ClientResources`]
//!   l'applique sans déconnexion.
//! - [`ConsoleCommand`] interprète les commandes texte (`restart inventaire`, `list`…).

mod bundle;
mod console;
mod error;
mod manager;
mod manifest;

pub use bundle::{BundleFile, ClientResources, ResourceBundle};
pub use console::{CONSOLE_HELP, ConsoleCommand};
pub use error::ResourceError;
pub use manager::{ResourceInfo, ResourceManager, ResourceState, RestartReport, Side};
pub use manifest::{
    RESOURCE_EXTENSION, RESOURCE_MANIFEST_VERSION, ResourceManifest, is_valid_resource_name,
};
