//! `se_platform` — services de plateforme du runtime (phases 16 et 61).
//!
//! [`Platform`] donne la même API avec ou sans Steam :
//! - succès ([`Platform::unlock_achievement`]) ;
//! - fichiers de réglages sauvegardés dans Steam Cloud ([`Platform::write_settings`]),
//!   toujours doublés d'une copie locale ;
//! - état de l'overlay Steam ([`Platform::overlay_enabled`]) ;
//! - phase 61 : appareil détecté et profil conseillé ([`device`], Steam Deck), présence
//!   enrichie, statistiques, classements et amis ([`social`]) ;
//! - Steam Workshop : publier un mod, lister les abonnements ([`workshop`]).
//!
//! Sans la feature `steam`, ou si Steam n'est pas lancé, tout fonctionne en **mode local**
//! (dossier utilisateur) : le jeu ne plante jamais parce que Steam manque.

pub mod device;
pub mod paths;
pub mod social;
pub mod workshop;

pub use workshop::{LOCAL_WORKSHOP_DIR, WorkshopItem, WorkshopMeta, WorkshopVisibility};

pub use device::{DeviceInfo, DeviceProbe, DeviceProfile, Os, STEAM_DECK_RESOLUTION};
pub use social::{FriendInfo, LeaderboardEntry, ScoreSubmitted};

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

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
    /// Identifiant de statistique, de classement ou de clé de présence invalide.
    #[error(
        "{kind} « {id} » invalide : 1 à 64 caractères, lettres, chiffres et « _ » \
         (ex. « parties_gagnees »)"
    )]
    BadId {
        /// Ce qui est nommé (statistique, classement, clé de présence).
        kind: String,
        /// Identifiant refusé.
        id: String,
    },
    /// Trop de clés de présence enrichie.
    #[error("présence enrichie : {max} clés au plus (Steam) ; clés actuelles : {keys}")]
    TooManyPresenceKeys {
        /// Limite.
        max: usize,
        /// Clés déjà posées.
        keys: String,
    },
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

/// Services de plateforme (Steam ou local). Ressource du monde ECS : le jeu, les scripts
/// et le MCP utilisent la même instance.
#[derive(bevy_ecs::prelude::Resource)]
pub struct Platform {
    backend: Backend,
    local_dir: PathBuf,
    status: String,
    unlocked: BTreeSet<String>,
    device: DeviceInfo,
    presence: BTreeMap<String, String>,
    stats: BTreeMap<String, i32>,
    boards: social::Boards,
    /// Résultats asynchrones de Steam (classements), lus par [`Platform::steam_events`].
    events: Arc<Mutex<Vec<String>>>,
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
        let stats = social::read_stats(&local_dir);
        let boards = social::read_boards(&local_dir);
        let (backend, status, startup) = Self::init_backend(config);
        let device = refine_device(&backend, device::detect(&DeviceProbe::current()));
        (
            Self {
                backend,
                local_dir,
                status,
                unlocked,
                device,
                presence: BTreeMap::new(),
                stats,
                boards,
                events: Arc::new(Mutex::new(Vec::new())),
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

    /// Appareil détecté (système, Steam Deck).
    #[must_use]
    pub fn device(&self) -> &DeviceInfo {
        &self.device
    }

    /// Profil conseillé pour l'appareil (fenêtre, texte, manette, rendu).
    #[must_use]
    pub fn profile(&self) -> DeviceProfile {
        DeviceProfile::for_device(&self.device)
    }

    /// Remplace l'appareil détecté (option `--deck` du client, tests).
    pub fn set_device(&mut self, device: DeviceInfo) {
        self.device = device;
    }

    /// Pose (`Some`) ou retire (`None`) une clé de présence enrichie : ce que les amis voient
    /// (« En partie — Niveau 3 »). `steam_display` choisit le texte localisé dans Steamworks.
    ///
    /// # Errors
    /// Clé invalide, valeur trop longue (256 octets), trop de clés, refus de Steam.
    pub fn set_rich_presence(
        &mut self,
        key: &str,
        value: Option<&str>,
    ) -> Result<(), PlatformError> {
        social::check_id("clé de présence", key)?;
        if let Some(v) = value {
            if v.len() > 256 {
                return Err(PlatformError::Steam(format!(
                    "présence « {key} » : {} octets, 256 au plus",
                    v.len()
                )));
            }
            if !self.presence.contains_key(key) && self.presence.len() >= social::MAX_PRESENCE_KEYS
            {
                return Err(PlatformError::TooManyPresenceKeys {
                    max: social::MAX_PRESENCE_KEYS,
                    keys: self.presence.keys().cloned().collect::<Vec<_>>().join(", "),
                });
            }
        }
        #[cfg(feature = "steam")]
        if let Backend::Steam(client) = &self.backend
            && !client.friends().set_rich_presence(key, value)
        {
            return Err(PlatformError::Steam(format!("présence « {key} » refusée")));
        }
        match value {
            Some(v) => self.presence.insert(key.to_owned(), v.to_owned()),
            None => self.presence.remove(key),
        };
        Ok(())
    }

    /// Présence enrichie actuelle.
    #[must_use]
    pub fn rich_presence(&self) -> &BTreeMap<String, String> {
        &self.presence
    }

    /// Fixe une statistique entière (déclarée dans Steamworks avec Steam).
    ///
    /// # Errors
    /// Nom invalide, statistique inconnue de l'App, écriture locale impossible.
    pub fn set_stat(&mut self, name: &str, value: i32) -> Result<(), PlatformError> {
        social::check_id("statistique", name)?;
        #[cfg(feature = "steam")]
        if let Backend::Steam(client) = &self.backend {
            let stats = client.user_stats();
            stats.set_stat_i32(name, value).map_err(|()| {
                PlatformError::Steam(format!(
                    "statistique « {name} » inconnue de cette App (la déclarer dans Steamworks)"
                ))
            })?;
            stats.store_stats().map_err(|()| {
                PlatformError::Steam("envoi des statistiques impossible".to_owned())
            })?;
        }
        self.stats.insert(name.to_owned(), value);
        self.write_local(
            social::STATS_FILE,
            social::stats_text(&self.stats).as_bytes(),
        )
    }

    /// Ajoute `delta` à une statistique et renvoie la nouvelle valeur.
    ///
    /// # Errors
    /// Voir [`Platform::set_stat`].
    pub fn add_stat(&mut self, name: &str, delta: i32) -> Result<i32, PlatformError> {
        let value = self.stat(name).saturating_add(delta);
        self.set_stat(name, value)?;
        Ok(value)
    }

    /// Valeur d'une statistique (0 si jamais posée).
    #[must_use]
    pub fn stat(&self, name: &str) -> i32 {
        self.stats.get(name).copied().unwrap_or(0)
    }

    /// Toutes les statistiques (copie locale).
    #[must_use]
    pub fn stats(&self) -> &BTreeMap<String, i32> {
        &self.stats
    }

    /// Envoie un score : garde le meilleur du joueur (plus grand = meilleur). Avec Steam, le
    /// classement est créé s'il manque et le score envoyé en arrière-plan (résultat dans
    /// [`Platform::steam_events`] après [`Platform::run_callbacks`]).
    ///
    /// # Errors
    /// Nom de classement invalide, écriture locale impossible.
    pub fn submit_score(
        &mut self,
        board: &str,
        player: &str,
        score: i32,
    ) -> Result<ScoreSubmitted, PlatformError> {
        social::check_id("classement", board)?;
        let player = social::clean_player(player);
        let players = self.boards.entry(board.to_owned()).or_default();
        let previous = players.get(&player).copied();
        let improved = previous.is_none_or(|p| score > p);
        if improved {
            players.insert(player.clone(), score);
        }
        let best = players.get(&player).copied().unwrap_or(score);
        let rank = social::ranked(players)
            .iter()
            .find(|e| e.player == player)
            .map_or(1, |e| e.rank);
        self.write_local(
            social::LEADERBOARDS_FILE,
            social::boards_text(&self.boards).as_bytes(),
        )?;
        #[cfg(feature = "steam")]
        if let Backend::Steam(client) = &self.backend {
            self.upload_steam_score(client, board, score);
        }
        Ok(ScoreSubmitted {
            board: board.to_owned(),
            best,
            improved,
            rank,
        })
    }

    #[cfg(feature = "steam")]
    fn upload_steam_score(&self, client: &steamworks::Client, board: &str, score: i32) {
        use steamworks::{LeaderboardDisplayType, LeaderboardSortMethod, UploadScoreMethod};
        let events = Arc::clone(&self.events);
        let owner = client.clone();
        let name = board.to_owned();
        client.user_stats().find_or_create_leaderboard(
            board,
            LeaderboardSortMethod::Descending,
            LeaderboardDisplayType::Numeric,
            move |found| {
                let push = |msg: String| {
                    events
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(msg);
                };
                match found {
                    Ok(Some(lb)) => {
                        let events = Arc::clone(&events);
                        owner.user_stats().upload_leaderboard_score(
                            &lb,
                            UploadScoreMethod::KeepBest,
                            score,
                            &[],
                            move |res| {
                                let msg = match res {
                                    Ok(Some(up)) => format!(
                                        "classement « {name} » : score {} envoyé, rang mondial {}",
                                        up.score, up.global_rank_new
                                    ),
                                    Ok(None) => format!("classement « {name} » : envoi refusé"),
                                    Err(e) => format!("classement « {name} » : {e}"),
                                };
                                events
                                    .lock()
                                    .unwrap_or_else(PoisonError::into_inner)
                                    .push(msg);
                            },
                        );
                    }
                    Ok(None) => push(format!("classement « {name} » introuvable sur Steam")),
                    Err(e) => push(format!("classement « {name} » : {e}")),
                }
            },
        );
    }

    /// Classement (copie locale), du meilleur au moins bon, `max` entrées au plus.
    #[must_use]
    pub fn leaderboard(&self, board: &str, max: usize) -> Vec<LeaderboardEntry> {
        self.boards
            .get(board)
            .map(|players| social::ranked(players).into_iter().take(max).collect())
            .unwrap_or_default()
    }

    /// Noms des classements locaux.
    #[must_use]
    pub fn leaderboards(&self) -> Vec<String> {
        self.boards.keys().cloned().collect()
    }

    /// Amis Steam (liste vide en mode local).
    #[must_use]
    pub fn friends(&self) -> Vec<FriendInfo> {
        match &self.backend {
            Backend::Local => Vec::new(),
            #[cfg(feature = "steam")]
            Backend::Steam(client) => {
                let app = client.utils().app_id().0;
                client
                    .friends()
                    .get_friends(steamworks::FriendFlags::IMMEDIATE)
                    .into_iter()
                    .map(|f| FriendInfo {
                        name: f.name(),
                        steam_id: f.id().raw(),
                        state: format!("{:?}", f.state()).to_lowercase(),
                        in_this_game: f.game_played().is_some_and(|g| g.game.app_id().0 == app),
                    })
                    .collect()
            }
        }
    }

    /// Vide et renvoie les résultats asynchrones de Steam reçus depuis le dernier appel.
    #[must_use]
    pub fn steam_events(&self) -> Vec<String> {
        std::mem::take(&mut *self.events.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn write_local(&self, name: &str, data: &[u8]) -> Result<(), PlatformError> {
        std::fs::create_dir_all(&self.local_dir).map_err(|e| io_err(&self.local_dir, &e))?;
        let path = self.local_dir.join(name);
        std::fs::write(&path, data).map_err(|e| io_err(&path, &e))
    }
}

/// Steam sait aussi reconnaître un Deck (ex. matériel non listé dans la DMI).
#[cfg_attr(not(feature = "steam"), allow(clippy::missing_const_for_fn))]
fn refine_device(backend: &Backend, mut device: DeviceInfo) -> DeviceInfo {
    #[cfg(feature = "steam")]
    if let Backend::Steam(client) = backend
        && !device.steam_deck
        && client.utils().is_steam_running_on_steam_deck()
    {
        device.steam_deck = true;
        device.reason = "Steam indique un Steam Deck".to_owned();
    }
    #[cfg(not(feature = "steam"))]
    let _ = (backend, &mut device);
    device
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
    fn stats_presence_and_leaderboards_locally() {
        let dir = temp_dir("social");
        let mut p = local(&dir);
        assert_eq!(p.add_stat("parties", 2).unwrap(), 2);
        assert_eq!(p.add_stat("parties", 1).unwrap(), 3);
        assert!(p.set_stat("mauvais nom", 1).is_err());
        p.set_rich_presence("steam_display", Some("#EnPartie"))
            .unwrap();
        p.set_rich_presence("niveau", Some("3")).unwrap();
        p.set_rich_presence("niveau", None).unwrap();
        assert_eq!(p.rich_presence().len(), 1);
        let first = p.submit_score("meilleur_score", "Ana", 120).unwrap();
        assert!(first.improved && first.rank == 1);
        p.submit_score("meilleur_score", "Bo", 300).unwrap();
        let worse = p.submit_score("meilleur_score", "Ana", 50).unwrap();
        assert!(!worse.improved);
        assert_eq!((worse.best, worse.rank), (120, 2));
        assert!(p.friends().is_empty());
        let again = local(&dir);
        assert_eq!(again.stat("parties"), 3);
        let board = again.leaderboard("meilleur_score", 10);
        assert_eq!(board[0].player, "Bo");
        assert_eq!(board[1].score, 120);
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
