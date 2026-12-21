//! Jeu lancé par le runtime : archive `data.sepak` (version distribuée), fichier `.seproj`
//! (développement) ou scène seule. Réglages du joueur sauvegardés via la plateforme.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use se_build::{DIST_PAK_NAME, ProjectFile, mount_pak};
use se_platform::{PlatformConfig, paths};
use serde::{Deserialize, Serialize};

/// Fichier de réglages du joueur (Steam Cloud + copie locale).
pub const SETTINGS_FILE: &str = "settings.toml";

/// Projet résolu au lancement.
#[derive(Debug, Clone)]
pub struct GameSource {
    /// Projet du jeu.
    pub project: ProjectFile,
    /// Scène de départ.
    pub scene: PathBuf,
    /// Dossier des assets.
    pub assets: PathBuf,
    /// Message pour la console (origine, cache…).
    pub origin: String,
}

impl GameSource {
    /// Archive `.sepak` montée dans le cache utilisateur du jeu.
    ///
    /// # Errors
    /// Archive illisible ou projet invalide.
    pub fn from_pak(pak: &Path) -> Result<Self> {
        // Le nom du jeu n'est connu qu'après lecture : cache commun, un sous-dossier par
        // nom d'archive (purgé à chaque nouvelle version).
        let stem = pak
            .file_stem()
            .map_or_else(|| "data".to_owned(), |s| s.to_string_lossy().into_owned());
        let exe = std::env::current_exe()
            .ok()
            .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "game".to_owned());
        let cache = paths::cache_dir(&exe).join(stem);
        let mounted = mount_pak(pak, &cache)?;
        Ok(Self {
            scene: mounted.start_scene(),
            assets: mounted.assets_dir(),
            origin: format!(
                "archive « {} » (empreinte {}, {})",
                pak.display(),
                mounted.hash,
                if mounted.reused {
                    format!("cache « {} »", mounted.root.display())
                } else {
                    format!("extraite dans « {} »", mounted.root.display())
                }
            ),
            project: mounted.project,
        })
    }

    /// Fichier `.seproj` lu directement (développement, sans build).
    ///
    /// # Errors
    /// Projet invalide.
    pub fn from_project(path: &Path) -> Result<Self> {
        let project = ProjectFile::load(path)?;
        let dir = path.parent().unwrap_or(Path::new("."));
        let assets = project.assets_dir(dir);
        Ok(Self {
            scene: assets.join(&project.start_scene),
            assets,
            origin: format!("projet « {} »", path.display()),
            project,
        })
    }

    /// `data.sepak` à côté de l'exécutable, s'il existe (jeu distribué) ; sur macOS, dans
    /// `../Resources` du paquet `.app` (phase 61).
    #[must_use]
    pub fn pak_next_to_exe() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        let dir = exe.parent()?;
        [
            dir.join(DIST_PAK_NAME),
            dir.join("../Resources").join(DIST_PAK_NAME),
        ]
        .into_iter()
        .find(|pak| pak.is_file())
    }

    /// Configuration de la plateforme pour ce jeu.
    #[must_use]
    pub fn platform_config(&self) -> PlatformConfig {
        PlatformConfig {
            game: self.project.executable_name(),
            steam_app_id: self.project.steam.map(|s| s.app_id),
            require_steam: self.project.steam.is_some_and(|s| s.require_steam),
            local_dir: None,
        }
    }
}

/// Réglages du joueur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerSettings {
    /// Version du format.
    pub version: u32,
    /// Filtrage 2D (`nearest` / `linear`).
    pub filter: String,
    /// Synchronisation verticale.
    pub vsync: bool,
}

impl PlayerSettings {
    /// Lit des réglages TOML.
    ///
    /// # Errors
    /// Texte invalide.
    pub fn from_bytes(data: &[u8]) -> Result<Self> {
        let text = std::str::from_utf8(data).context("réglages : texte UTF-8 attendu")?;
        toml::from_str(text).context("réglages : TOML invalide")
    }

    /// Texte TOML des réglages.
    ///
    /// # Errors
    /// Ne devrait pas arriver.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(toml::to_string(self)
            .context("réglages : sérialisation impossible")?
            .into_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let s = PlayerSettings {
            version: 1,
            filter: "linear".to_owned(),
            vsync: false,
        };
        assert_eq!(
            PlayerSettings::from_bytes(&s.to_bytes().unwrap()).unwrap(),
            s
        );
        assert!(PlayerSettings::from_bytes(b"nope").is_err());
    }
}
