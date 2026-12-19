//! `se_community` — outils communauté (phase 62).
//!
//! - [`DirectoryServer`] / [`DirectoryClient`] / [`Heartbeat`] : annuaire de serveurs HTTP
//!   (enregistrement, battements, liste pour le navigateur de serveurs du launcher) ; il sert
//!   aussi le fil d'actualités et le manifeste du launcher.
//! - [`ModerationList`] / [`ModerationWatcher`] : bannissements et signalements
//!   (`moderation.json`), relus à chaud par le serveur de jeu.
//! - [`NewsFeed`] : actualités (`news.json`).
//! - [`LauncherManifest`] : dernière version, version minimale, notes.
//!
//! Tous les fichiers sont du JSON lisible avec un champ `version`.

mod directory;
mod error;
mod manifest;
mod moderation;
mod news;

pub use directory::{
    DEFAULT_HEARTBEAT, DEFAULT_TTL, DIRECTORY_VERSION, DirectoryClient, DirectoryOptions,
    DirectoryServer, EntrySource, Heartbeat, MAX_SERVERS, ServerEntry, ServerList, ServerListing,
};
pub use error::CommunityError;
pub use manifest::{
    LAUNCHER_MANIFEST_FILE, LAUNCHER_MANIFEST_VERSION, LauncherManifest, VersionStatus,
    compare_versions,
};
pub use moderation::{
    Ban, MODERATION_FILE, MODERATION_VERSION, ModerationList, ModerationWatcher, Report,
    ReportStatus,
};
pub use news::{NEWS_FILE, NEWS_VERSION, NewsFeed, NewsItem};

/// Secondes Unix actuelles.
#[must_use]
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
