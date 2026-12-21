//! Fil d'actualités du jeu (`news.json`, versionné), affiché par le launcher.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{CommunityError, check_version, load_json, save_json};

/// Version actuelle du fil d'actualités.
pub const NEWS_VERSION: u32 = 1;
/// Nom de fichier conventionnel.
pub const NEWS_FILE: &str = "news.json";

/// Une actualité.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewsItem {
    /// Numéro unique.
    pub id: u64,
    /// Titre.
    pub title: String,
    /// Texte.
    pub body: String,
    /// Date (secondes Unix).
    #[serde(default)]
    pub at: u64,
    /// Étiquettes (« mise à jour », « événement »…).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

/// Contenu de `news.json` (le plus récent en premier).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewsFeed {
    /// Version ([`NEWS_VERSION`]).
    pub version: u32,
    /// Actualités, la plus récente en premier.
    #[serde(default)]
    pub items: Vec<NewsItem>,
}

impl Default for NewsFeed {
    fn default() -> Self {
        Self {
            version: NEWS_VERSION,
            items: Vec::new(),
        }
    }
}

impl NewsFeed {
    /// Lit le fil (vide s'il n'existe pas).
    ///
    /// # Errors
    /// Fichier illisible ou invalide.
    pub fn load(path: &Path) -> Result<Self, CommunityError> {
        let feed: Self = load_json(path)?;
        check_version(path, feed.version, NEWS_VERSION)?;
        Ok(feed)
    }

    /// Lit un fil depuis un texte JSON (réponse HTTP).
    ///
    /// # Errors
    /// JSON invalide ou version non gérée.
    pub fn from_json(text: &str, origin: &str) -> Result<Self, CommunityError> {
        let path = Path::new(origin);
        let feed: Self =
            serde_json::from_str(text).map_err(|e| crate::error::format_err(path, e))?;
        check_version(path, feed.version, NEWS_VERSION)?;
        Ok(feed)
    }

    /// Écrit le fil.
    ///
    /// # Errors
    /// Écriture impossible.
    pub fn save(&self, path: &Path) -> Result<(), CommunityError> {
        save_json(path, self)
    }

    /// Publie une actualité en tête du fil ; renvoie son numéro.
    ///
    /// # Errors
    /// Titre vide.
    pub fn post(
        &mut self,
        title: &str,
        body: &str,
        tags: Vec<String>,
        at: u64,
    ) -> Result<u64, CommunityError> {
        if title.trim().is_empty() {
            return Err(CommunityError::Invalid(
                "titre d'actualité vide : donner « title »".into(),
            ));
        }
        let id = self.items.iter().map(|i| i.id).max().unwrap_or(0) + 1;
        self.items.insert(
            0,
            NewsItem {
                id,
                title: title.trim().into(),
                body: body.into(),
                at,
                tags,
            },
        );
        Ok(id)
    }
}
