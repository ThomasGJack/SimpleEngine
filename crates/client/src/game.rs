//! Jeu lancé par le runtime : archive `data.sepak` (version distribuée), fichier `.seproj`
//! (développement) ou scène seule. Réglages du joueur sauvegardés via la plateforme.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use se_build::{DIST_PAK_NAME, MountedPak, ProjectFile, mount_pak, mounted_pak};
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
    /// Phase 87 : mods actifs (scripts Luau) et leur ordre de chargement.
    pub mods: Option<(Vec<se_mods::ModPackage>, se_mods::LoadOrder)>,
}

/// Phase 87 : témoin du lancement avec des mods (effacé à la sortie normale).
static MODS_GUARD: std::sync::OnceLock<se_mods::CrashGuard> = std::sync::OnceLock::new();

/// Sortie normale du jeu : le prochain lancement ne passera pas en mode sans échec.
pub fn finish_mods() {
    if let Some(guard) = MODS_GUARD.get() {
        guard.end();
    }
}

/// `.seproj` désigné par `path` : le fichier lui-même, ou celui du dossier du projet.
///
/// # Errors
/// Dossier illisible ou sans `.seproj`.
pub fn project_file(path: &Path) -> Result<PathBuf> {
    if path.is_dir() {
        Ok(se_starter::project_file_in(path)?)
    } else {
        Ok(path.to_path_buf())
    }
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
        Ok(Self::from_mounted(
            mounted,
            &format!("« {} »", pak.display()),
            &exe,
        ))
    }

    /// Jeu d'une application Android (phase 147) : `hash` est l'empreinte de l'archive livrée
    /// avec elle, que `copy` écrit dans un fichier si elle n'est pas déjà extraite.
    ///
    /// # Errors
    /// Archive illisible, projet invalide ou stockage plein.
    pub fn from_app(hash: &str, copy: impl FnOnce(&Path) -> Result<()>) -> Result<Self> {
        const NAME: &str = "game";
        let cache = paths::cache_dir(NAME).join("data");
        let mounted = match mounted_pak(hash, &cache)? {
            Some(mounted) => mounted,
            None => {
                let pak = paths::cache_dir(NAME).join(DIST_PAK_NAME);
                std::fs::create_dir_all(paths::cache_dir(NAME))?;
                let mounted = copy(&pak).and_then(|()| Ok(mount_pak(&pak, &cache)?));
                let _ = std::fs::remove_file(&pak);
                mounted?
            }
        };
        Ok(Self::from_mounted(mounted, "de l'application", NAME))
    }

    fn from_mounted(mounted: MountedPak, pak: &str, exe: &str) -> Self {
        // Phase 101 : textures déjà décodées gardées d'un lancement à l'autre (à côté des
        // extractions, pas dedans : la purge des anciennes versions ne les touche pas).
        se_render::set_prepared_cache_dir(Some(paths::cache_dir(exe).join("prepared")));
        Self {
            scene: mounted.start_scene(),
            assets: mounted.assets_dir(),
            origin: format!(
                "archive {pak} (empreinte {}, {})",
                mounted.hash,
                if mounted.reused {
                    format!("cache « {} »", mounted.root.display())
                } else {
                    format!("extraite dans « {} »", mounted.root.display())
                }
            ),
            project: mounted.project,
            mods: None,
        }
    }

    /// Garde d'un lancement à l'autre les modèles et les images préparés des projets ouverts sans
    /// export : l'éditeur et `--project` partagent ce cache. Un jeu exporté a le sien.
    pub fn keep_prepared_assets() {
        se_render::set_prepared_cache_dir(Some(paths::cache_dir("client").join("prepared")));
    }

    /// Projet lu directement (développement, sans build) : son `.seproj` ou son dossier.
    ///
    /// # Errors
    /// Projet invalide.
    pub fn from_project(path: &Path) -> Result<Self> {
        let path = &project_file(path)?;
        let project = ProjectFile::load(path)?;
        let dir = path.parent().unwrap_or(Path::new("."));
        let assets = project.assets_dir(dir);
        Ok(Self {
            scene: assets.join(&project.start_scene),
            assets,
            origin: format!("projet « {} »", path.display()),
            project,
            mods: None,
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

    /// Phase 89 : profil de mods du joueur (`profils/<nom>/mods/` dans ses données), avec
    /// installation d'un modpack par code court et mise à jour depuis un dépôt. Renvoie le
    /// dossier des mods du profil et les lignes du journal.
    ///
    /// # Errors
    /// Nom de profil invalide, dépôt illisible, code inconnu, archive altérée.
    pub fn prepare_profile(
        &self,
        profile: Option<&str>,
        depot: Option<&Path>,
        pack: Option<&str>,
        update: bool,
        portal: Option<(&str, &str)>,
    ) -> Result<(PathBuf, Vec<String>)> {
        let profiles =
            se_mods::Profiles::new(&paths::user_data_dir(&self.project.executable_name()));
        let profile = match profile {
            Some(name) => profiles.set_active(name)?,
            None => profiles.active()?,
        };
        let mut lines = vec![format!(
            "profil de mods « {} » ({} mod(s))",
            profile.name,
            profile.installed().len()
        )];
        if pack.is_some() || update {
            let depot = depot.context("--modpack et --mods-update demandent --depot DOSSIER")?;
            let mut registry = se_mods::ModRegistry::open(depot)?;
            if let Some(code) = pack {
                lines.extend(registry.install_pack(code, &profile)?);
            }
            if update {
                let journal = registry.update_all(&profile)?;
                if journal.is_empty() {
                    lines.push("mods à jour".to_owned());
                }
                lines.extend(journal);
            }
        }
        // Phase 90 : installation depuis le portail (mod approuvé, vérifié par hash et clé).
        if let Some((url, id)) = portal {
            let path = se_mods::portal_install(url, id, &profile)?;
            lines.push(format!("installé depuis le portail : {}", path.display()));
        }
        Ok((profile.mods_dir(), lines))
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
        // Phase 87 : mode sans échec si le dernier lancement avec des mods a planté.
        let guard = se_mods::CrashGuard::new(&cache);
        if let Some(previous) = guard.previous_crash() {
            return Ok(vec![format!(
                "mode sans échec : le dernier lancement avec des mods ({}) s'est arrêté brutalement ;                  aucun mod cette fois, relancer pour réessayer",
                if previous.is_empty() {
                    "aucun".to_owned()
                } else {
                    previous.join(", ")
                }
            )]);
        }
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
        guard.begin(
            &activation
                .active
                .iter()
                .map(|m| m.id.clone())
                .collect::<Vec<_>>(),
        );
        let _ = MODS_GUARD.set(guard);
        self.mods = Some((activation.packages.clone(), activation.order.clone()));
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

    /// Phase 87 : charge les scripts Luau des mods actifs dans leur propre hôte (permissions
    /// et hooks accordés par `[mods]`) et l'ajoute aux systèmes à pas fixe.
    ///
    /// # Errors
    /// Hôte Luau impossible à créer.
    pub fn start_mod_scripts(&self, engine: &mut se_core::Engine) -> Result<Vec<String>> {
        let Some((packages, order)) = &self.mods else {
            return Ok(Vec::new());
        };
        let staging = paths::cache_dir(&self.project.executable_name()).join("mods/scripts");
        let config = se_mods::ModRuntimeConfig {
            side: se_mods::ModSide::Server,
            granted: self.project.mods.permissions.clone(),
            hooks: self.project.mods.hooks.clone(),
        };
        let mut runtime = se_mods::ModRuntime::new(&staging, engine.registry.clone(), config)?;
        let mut lines: Vec<String> = runtime
            .load(packages, order)
            .into_iter()
            .map(|r| format!("mod « {} » refusé : {}", r.id, r.reason))
            .collect();
        if runtime.has_scripts() {
            lines.push(format!(
                "scripts des mods : {} (API {})",
                runtime.active().join(", "),
                se_mods::MOD_API_VERSION
            ));
            engine.world.insert_non_send(runtime);
            engine.add_fixed_systems(se_mods::run_mods);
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
