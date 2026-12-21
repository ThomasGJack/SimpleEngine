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
        // Phase 101 : textures déjà décodées gardées d'un lancement à l'autre (à côté des
        // extractions, pas dedans : la purge des anciennes versions ne les touche pas).
        se_render::set_prepared_cache_dir(Some(paths::cache_dir(&exe).join("prepared")));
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

    /// `data.sepak` à côté de l'exécutable, s'il existe (jeu distribué).
    #[must_use]
    pub fn pak_next_to_exe() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        let pak = exe.parent()?.join(DIST_PAK_NAME);
        pak.is_file().then_some(pak)
    }

    /// Phase 86 : pose les mods de `mods_dir` (défaut : `mods/` à côté de l'exe) sur les
    /// assets du jeu, si le jeu les accepte. Un mod invalide est refusé avec sa raison ; un
    /// conflit entre deux mods bloque le lancement.
    ///
    /// Renvoie les lignes à afficher dans la console.
    ///
    /// # Errors
    /// Conflit de patchs, dépendances en boucle, cache impossible à écrire.
    pub fn apply_mods(&mut self, mods_dir: Option<&Path>) -> Result<Vec<String>> {
        let dir = match mods_dir {
            Some(d) => d.to_path_buf(),
            None => match std::env::current_exe()
                .ok()
                .and_then(|e| e.parent().map(|p| p.join("mods")))
            {
                Some(d) => d,
                None => return Ok(Vec::new()),
            },
        };
        if se_mods::find_mods(&dir).is_empty() {
            return Ok(Vec::new());
        }
        let cache = paths::cache_dir(&self.project.executable_name()).join("mods");
        let game = se_mods::GameInfo::from_project(&self.project);
        let activation = se_mods::activate(
            &self.assets,
            &game,
            &dir,
            &cache,
            se_mods::LoadPolicy::default(),
        )
        .map_err(|e| anyhow::anyhow!("mods : {e} (lancer avec --no-mods pour jouer sans mods)"))?;
        let mut lines: Vec<String> = activation
            .refused
            .iter()
            .map(|r| format!("mod « {} » refusé : {}", r.id, r.reason))
            .collect();
        lines.push(activation.summary());
        if !activation.active.is_empty() {
            let start = self
                .scene
                .strip_prefix(&self.assets)
                .map(Path::to_path_buf)
                .unwrap_or_else(|_| PathBuf::from(&self.project.start_scene));
            self.assets = activation.assets.clone();
            self.scene = self.assets.join(start);
            self.origin
                .push_str(&format!(", mods posés dans « {} »", self.assets.display()));
        }
        Ok(lines)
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
