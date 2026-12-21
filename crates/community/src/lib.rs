//! `se_community` — outils communauté (phase 62).
//!
//! - [`NewsFeed`] : actualités (`news.json`), écrites par l'IA (outil MCP `post_news`) et
//!   affichées par le launcher.
//! - [`LauncherManifest`] : dernière version, version minimale, notes.
//! - [`fetch_text`] : lit un fichier local ou une URL `http(s)://` (hébergement statique).
//!
//! La liste des serveurs vient du serveur maître de la phase 37 (`se_lobby::MasterClient`),
//! la modération (bans, signalements) de l'administration de la phase 39 (`se_admin`) : ce
//! crate ne les refait pas. Tous les fichiers sont du JSON lisible avec un champ `version`.

mod error;
mod manifest;
mod news;

pub use error::CommunityError;
pub use manifest::{
    LAUNCHER_MANIFEST_FILE, LAUNCHER_MANIFEST_VERSION, LauncherManifest, VersionStatus,
    compare_versions,
};
pub use news::{NEWS_FILE, NEWS_VERSION, NewsFeed, NewsItem};

/// Secondes Unix actuelles.
#[must_use]
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Lit `source` : URL `http://` ou `https://` (délai de 5 s), sinon chemin de fichier.
///
/// # Errors
/// Fichier illisible, serveur injoignable ou réponse en erreur.
pub fn fetch_text(source: &str) -> Result<String, CommunityError> {
    if source.starts_with("http://") || source.starts_with("https://") {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(5)))
            .build()
            .into();
        let http = |message: String| CommunityError::Http {
            url: source.to_owned(),
            message,
        };
        let mut response = agent.get(source).call().map_err(|e| http(e.to_string()))?;
        response
            .body_mut()
            .read_to_string()
            .map_err(|e| http(e.to_string()))
    } else {
        let path = std::path::Path::new(source);
        std::fs::read_to_string(path).map_err(|e| error::io_err(path, &e))
    }
}
