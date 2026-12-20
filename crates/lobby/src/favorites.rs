//! Serveurs favoris du joueur, rangés dans son dossier de données
//! (`se_platform::user_data_dir`) : `favorites.json`, versionné.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::LobbyError;

/// Version du format des favoris.
pub const FAVORITES_VERSION: u32 = 1;
/// Nom du fichier dans le dossier de données du joueur.
pub const FAVORITES_FILE: &str = "favorites.json";

/// Un serveur favori.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Favorite {
    /// Adresse `ip:port` (ou adresse relais).
    pub address: String,
    /// Nom affiché au moment de l'ajout.
    pub name: String,
    /// Ajouté le (ms depuis l'époque Unix).
    pub added_at_ms: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct FavoritesFile {
    version: u32,
    servers: Vec<Favorite>,
}

/// Favoris d'un joueur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Favorites {
    path: PathBuf,
    servers: Vec<Favorite>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

impl Favorites {
    /// Chemin par défaut pour le jeu `game`.
    #[must_use]
    pub fn default_path(game: &str) -> PathBuf {
        se_platform::paths::user_data_dir(game).join(FAVORITES_FILE)
    }

    /// Lit le fichier (liste vide s'il n'existe pas).
    ///
    /// # Errors
    /// [`LobbyError::File`] si le JSON est invalide ou de version inconnue.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, LobbyError> {
        let path = path.as_ref().to_owned();
        if !path.exists() {
            return Ok(Self {
                path,
                servers: Vec::new(),
            });
        }
        let text = std::fs::read_to_string(&path).map_err(|e| LobbyError::file(&path, e))?;
        let file: FavoritesFile =
            serde_json::from_str(&text).map_err(|e| LobbyError::file(&path, e))?;
        if file.version != FAVORITES_VERSION {
            return Err(LobbyError::file(
                &path,
                format!(
                    "version {} inconnue (gérée : {FAVORITES_VERSION})",
                    file.version
                ),
            ));
        }
        Ok(Self {
            path,
            servers: file.servers,
        })
    }

    /// Écrit le fichier (écriture atomique).
    ///
    /// # Errors
    /// [`LobbyError::File`].
    pub fn save(&self) -> Result<(), LobbyError> {
        let file = FavoritesFile {
            version: FAVORITES_VERSION,
            servers: self.servers.clone(),
        };
        let text =
            serde_json::to_string_pretty(&file).map_err(|e| LobbyError::file(&self.path, e))?;
        if let Some(dir) = self.path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| LobbyError::file(&self.path, e))?;
        }
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, text).map_err(|e| LobbyError::file(&self.path, e))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| LobbyError::file(&self.path, e))
    }

    /// Favoris dans l'ordre d'ajout.
    #[must_use]
    pub fn servers(&self) -> &[Favorite] {
        &self.servers
    }

    /// Vrai si l'adresse est en favori.
    #[must_use]
    pub fn contains(&self, address: &str) -> bool {
        self.servers.iter().any(|f| f.address == address)
    }

    /// Ajoute un serveur (renomme s'il y était déjà). Renvoie `true` s'il est nouveau.
    pub fn add(&mut self, address: &str, name: &str) -> bool {
        if let Some(f) = self.servers.iter_mut().find(|f| f.address == address) {
            f.name = name.to_owned();
            return false;
        }
        self.servers.push(Favorite {
            address: address.to_owned(),
            name: name.to_owned(),
            added_at_ms: now_ms(),
        });
        true
    }

    /// Retire un serveur. Renvoie `true` s'il y était.
    pub fn remove(&mut self, address: &str) -> bool {
        let before = self.servers.len();
        self.servers.retain(|f| f.address != address);
        self.servers.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let dir = std::env::temp_dir().join(format!("se_lobby_fav_{}", std::process::id()));
        let path = dir.join(FAVORITES_FILE);
        let mut fav = Favorites::load(&path).unwrap();
        assert!(fav.add("127.0.0.1:5000", "Local"));
        assert!(!fav.add("127.0.0.1:5000", "Local 2"));
        assert!(fav.add("10.0.0.2:5000", "LAN"));
        assert!(fav.remove("10.0.0.2:5000"));
        fav.save().unwrap();
        let fav = Favorites::load(&path).unwrap();
        assert_eq!(fav.servers().len(), 1);
        assert_eq!(fav.servers()[0].name, "Local 2");
        assert!(Favorites::default_path("Demo").ends_with(FAVORITES_FILE));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
