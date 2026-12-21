//! `se_platform` — services de plateforme du runtime (phase 16).
//!
//! [`Platform`] donne la même API avec ou sans Steam :
//! - succès ([`Platform::unlock_achievement`]) ;
//! - fichiers de réglages sauvegardés dans Steam Cloud ([`Platform::write_settings`]),
//!   toujours doublés d'une copie locale ;
//! - état de l'overlay Steam ([`Platform::overlay_enabled`]),
//! - Steam Workshop : publier un mod, lister les abonnements ([`workshop`]).
//!
//! Sans la feature `steam`, ou si Steam n'est pas lancé, tout fonctionne en **mode local**
//! (dossier utilisateur) : le jeu ne plante jamais parce que Steam manque.

pub mod paths;
pub mod workshop;

pub use workshop::{LOCAL_WORKSHOP_DIR, WorkshopItem, WorkshopMeta, WorkshopVisibility};

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Erreur de plateforme.
#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    /// Nom de fichier de réglages refusé.
    #[error(
        "nom de fichier de réglages « {0} » refusé : lettres, chiffres, « . », « - », « _ » \
         seulement, sans dossier"
    )]
    BadName(String),
    /// Identifiant de succès vide ou invalide.
    #[error("identifiant de succès « {0} » invalide (attendu : ex. « ACH_WIN_ONE_GAME »)")]
    BadAchievement(String),
    /// Steam a refusé l'opération.
    #[error("Steam : {0}")]
    Steam(String),
    /// Erreur d'entrée/sortie locale.
    #[error("« {path} » : {reason}")]
    Io {
        /// Fichier concerné.
        path: String,
        /// Message du système.
        reason: String,
    },
}

fn io_err(path: &Path, err: &std::io::Error) -> PlatformError {
    PlatformError::Io {
        path: path.display().to_string(),
        reason: err.to_string(),
    }
}

/// Configuration de la plateforme.
#[derive(Debug, Clone)]
pub struct PlatformConfig {
    /// Nom court du jeu (dossier utilisateur).
    pub game: String,
    /// App ID Steam (`None` : pas de Steam).
    pub steam_app_id: Option<u32>,
    /// Si `true` et que le jeu n'a pas été lancé par Steam, demande à Steam de le relancer.
    pub require_steam: bool,
    /// Dossier local (défaut : [`paths::user_data_dir`]).
    pub local_dir: Option<PathBuf>,
}

/// Résultat de l'initialisation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Startup {
    /// Continuer normalement.
    Continue,
    /// Steam relance le jeu : quitter tout de suite.
    RestartingThroughSteam,
}

enum Backend {
    Local,
    #[cfg(feature = "steam")]
    Steam(steamworks::Client),
}

/// Services de plateforme (Steam ou local).
pub struct Platform {
    backend: Backend,
    local_dir: PathBuf,
    status: String,
    unlocked: BTreeSet<String>,
}

const ACHIEVEMENTS_FILE: &str = "achievements.txt";

impl Platform {
    /// Initialise Steam si possible, sinon le mode local. Ne échoue jamais : la raison d'un
    /// repli est dans [`Platform::status`].
    #[must_use]
    pub fn init(config: &PlatformConfig) -> (Self, Startup) {
        let local_dir = config
            .local_dir
            .clone()
            .unwrap_or_else(|| paths::user_data_dir(&config.game));
        let unlocked = read_local_achievements(&local_dir);
        let (backend, status, startup) = Self::init_backend(config);
        (
            Self {
                backend,
                local_dir,
                status,
                unlocked,
            },
            startup,
        )
    }

    #[cfg(feature = "steam")]
    fn init_backend(config: &PlatformConfig) -> (Backend, String, Startup) {
        let Some(app_id) = config.steam_app_id else {
            return (
                Backend::Local,
                "mode local : pas d'App ID Steam dans le projet".to_owned(),
                Startup::Continue,
            );
        };
        let id = steamworks::AppId(app_id);
        if config.require_steam && steamworks::restart_app_if_necessary(id) {
            return (
                Backend::Local,
                format!("relance via Steam (App {app_id})"),
                Startup::RestartingThroughSteam,
            );
        }
        match steamworks::Client::init_app(id) {
            Ok(client) => {
                let status = format!(
                    "Steam actif (App {app_id}, overlay {})",
                    if client.utils().is_overlay_enabled() {
                        "actif"
                    } else {
                        "inactif"
                    }
                );
                (Backend::Steam(client), status, Startup::Continue)
            }
            Err(err) => (
                Backend::Local,
                format!(
                    "mode local : Steam indisponible ({err}) ; lancer le client Steam \
                     et posséder l'App {app_id}"
                ),
                Startup::Continue,
            ),
        }
    }

    #[cfg(not(feature = "steam"))]
    fn init_backend(config: &PlatformConfig) -> (Backend, String, Startup) {
        let status = match config.steam_app_id {
            Some(app) => format!(
                "mode local : runtime compilé sans Steam (App {app} ignorée ; build avec --steam)"
            ),
            None => "mode local".to_owned(),
        };
        (Backend::Local, status, Startup::Continue)
    }

    /// `true` si Steam est actif.
    #[must_use]
    pub fn is_steam(&self) -> bool {
        !matches!(self.backend, Backend::Local)
    }

    /// Description de l'état (Steam actif, ou raison du mode local).
    #[must_use]
    pub fn status(&self) -> &str {
        &self.status
    }

    /// Dossier local (réglages, succès hors Steam).
    #[must_use]
    pub fn local_dir(&self) -> &Path {
        &self.local_dir
    }

    /// Traite les événements Steam. À appeler une fois par image.
    pub fn run_callbacks(&self) {
        #[cfg(feature = "steam")]
        if let Backend::Steam(client) = &self.backend {
            client.run_callbacks();
        }
    }

    /// `true` si l'overlay Steam est disponible (Maj+Tab).
    #[must_use]
    pub fn overlay_enabled(&self) -> bool {
        match &self.backend {
            Backend::Local => false,
            #[cfg(feature = "steam")]
            Backend::Steam(client) => client.utils().is_overlay_enabled(),
        }
    }

    /// Débloque un succès (identifiant défini dans Steamworks). Toujours noté localement.
    /// Renvoie `true` s'il vient d'être débloqué.
    ///
    /// # Errors
    /// Identifiant invalide, Steam refuse (succès inconnu de l'App), écriture locale
    /// impossible.
    pub fn unlock_achievement(&mut self, id: &str) -> Result<bool, PlatformError> {
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(PlatformError::BadAchievement(id.to_owned()));
        }
        #[cfg(feature = "steam")]
        if let Backend::Steam(client) = &self.backend {
            let stats = client.user_stats();
            stats.achievement(id).set().map_err(|()| {
                PlatformError::Steam(format!(
                    "succès « {id} » inconnu de cette App (le déclarer dans Steamworks)"
                ))
            })?;
            stats
                .store_stats()
                .map_err(|()| PlatformError::Steam("envoi des succès impossible".to_owned()))?;
        }
        let new = self.unlocked.insert(id.to_owned());
        if new {
            self.save_local_achievements()?;
        }
        Ok(new)
    }

    /// Succès débloqués (copie locale).
    #[must_use]
    pub fn unlocked_achievements(&self) -> Vec<String> {
        self.unlocked.iter().cloned().collect()
    }

    fn save_local_achievements(&self) -> Result<(), PlatformError> {
        let text: String = self.unlocked.iter().map(|a| format!("{a}\n")).collect();
        self.write_local(ACHIEVEMENTS_FILE, text.as_bytes())
    }

    /// Lit un fichier de réglages : Steam Cloud d'abord, sinon la copie locale.
    ///
    /// # Errors
    /// Nom refusé ou lecture impossible.
    pub fn read_settings(&self, name: &str) -> Result<Option<Vec<u8>>, PlatformError> {
        check_name(name)?;
        #[cfg(feature = "steam")]
        if let Backend::Steam(client) = &self.backend {
            let file = client.remote_storage().file(name);
            if file.exists() {
                let mut data = Vec::new();
                std::io::Read::read_to_end(&mut file.read(), &mut data)
                    .map_err(|e| PlatformError::Steam(format!("lecture de « {name} » : {e}")))?;
                return Ok(Some(data));
            }
        }
        let path = self.local_dir.join(name);
        match std::fs::read(&path) {
            Ok(data) => Ok(Some(data)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io_err(&path, &e)),
        }
    }

    /// Écrit un fichier de réglages : copie locale + Steam Cloud si Steam est actif.
    ///
    /// # Errors
    /// Nom refusé, écriture locale ou Steam impossible.
    pub fn write_settings(&self, name: &str, data: &[u8]) -> Result<(), PlatformError> {
        check_name(name)?;
        self.write_local(name, data)?;
        #[cfg(feature = "steam")]
        if let Backend::Steam(client) = &self.backend {
            let mut writer = client.remote_storage().file(name).write();
            std::io::Write::write_all(&mut writer, data)
                .map_err(|e| PlatformError::Steam(format!("Steam Cloud, « {name} » : {e}")))?;
        }
        Ok(())
    }

    fn write_local(&self, name: &str, data: &[u8]) -> Result<(), PlatformError> {
        std::fs::create_dir_all(&self.local_dir).map_err(|e| io_err(&self.local_dir, &e))?;
        let path = self.local_dir.join(name);
        std::fs::write(&path, data).map_err(|e| io_err(&path, &e))
    }
}

fn check_name(name: &str) -> Result<(), PlatformError> {
    let ok = !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if ok {
        Ok(())
    } else {
        Err(PlatformError::BadName(name.to_owned()))
    }
}

fn read_local_achievements(dir: &Path) -> BTreeSet<String> {
    std::fs::read_to_string(dir.join(ACHIEVEMENTS_FILE))
        .map(|text| {
            text.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(dir: &Path) -> Platform {
        Platform::init(&PlatformConfig {
            game: "test".to_owned(),
            steam_app_id: None,
            require_steam: false,
            local_dir: Some(dir.to_path_buf()),
        })
        .0
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("se_platform_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn settings_round_trip_locally() {
        let dir = temp_dir("settings");
        let p = local(&dir);
        assert!(!p.is_steam());
        assert_eq!(p.read_settings("settings.toml").unwrap(), None);
        p.write_settings("settings.toml", b"vsync = true").unwrap();
        assert_eq!(
            p.read_settings("settings.toml").unwrap().as_deref(),
            Some(&b"vsync = true"[..])
        );
        assert!(p.write_settings("../evil", b"x").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn achievements_persist_locally() {
        let dir = temp_dir("ach");
        let mut p = local(&dir);
        assert!(p.unlock_achievement("ACH_FIRST_LAUNCH").unwrap());
        assert!(!p.unlock_achievement("ACH_FIRST_LAUNCH").unwrap());
        assert!(p.unlock_achievement("bad id").is_err());
        let again = local(&dir);
        assert_eq!(again.unlocked_achievements(), vec!["ACH_FIRST_LAUNCH"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_steam_falls_back_to_local() {
        let dir = temp_dir("fallback");
        let (p, startup) = Platform::init(&PlatformConfig {
            game: "test".to_owned(),
            steam_app_id: Some(480),
            require_steam: false,
            local_dir: Some(dir.clone()),
        });
        assert_eq!(startup, Startup::Continue);
        assert!(!p.is_steam(), "pas de client Steam dans les tests");
        assert!(p.status().starts_with("mode local"), "{}", p.status());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
