//! `se_assets` — streaming d'assets (niveau 2 des mises à jour à chaud).
//!
//! Phase 12. Chaîne complète :
//!
//! 1. Le serveur calcule le [`AssetManifest`] de son dossier d'assets (hash SHA-256 par
//!    fichier, taille, zone) et le publie par HTTP avec [`AssetServer`].
//! 2. Le client compare ce manifeste à son [`AssetCache`] ([`diff`]) en ne gardant que les
//!    zones demandées ([`ZoneSet`]), télécharge en arrière-plan ce qui manque
//!    ([`AssetStreamer`]), vérifie chaque hash, puis purge les anciens fichiers du cache.
//! 3. L'application reçoit un [`AssetEvent::Synced`] et recharge les textures modifiées
//!    sans redémarrer.
//!
//! Le serveur annonce chaque nouvelle publication (`push_assets`) par un numéro de
//! révision que les clients attendent en « long polling » : la mise à jour arrive presque
//! immédiatement, sans dépendre du réseau de jeu.

mod cache;
mod diff;
mod error;
mod hash;
mod manifest;
mod server;
mod streamer;

pub use cache::{AssetCache, CACHE_INDEX_FILE, resolve_in};
pub use diff::{AssetDiff, ZoneSet, diff};
pub use error::AssetError;
pub use hash::{hash_bytes, hash_file};
pub use manifest::{
    AssetEntry, AssetManifest, COMMON_ZONE, MANIFEST_EXTENSION, MANIFEST_VERSION, ManifestChanges,
    zone_of,
};
pub use server::{AssetServer, PushReport};
pub use streamer::{AssetEvent, AssetStreamer, DownloadProgress, StreamerConfig, SyncReport};
