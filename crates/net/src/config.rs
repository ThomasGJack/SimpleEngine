//! Configuration du serveur : fichier `.seserver` (TOML versionné).
//!
//! ```toml
//! version = 1
//! name = "Mon serveur"
//! bind = "0.0.0.0"
//! port = 5000
//! slots = 64
//! tick_rate = 20.0
//! scene = "scenes/net_arena.sescene"   # relatif au dossier du fichier, optionnel
//! player_sprite = "test/smiley_16.png"
//! player_speed = 4.0
//! spawn = [0.0, 0.0]
//! aoi_cell_size = 50.0                # zone d'intérêt : cellules de 50 m
//! bot_area = [500.0, 500.0]           # demi-taille de la zone des bots
//! # Phase 18 — monde 3D : les joueurs et bots sont des modèles animés (Transform3d), le
//! # plan de jeu est X / −Z ; « spawn » et « bot_area » sont alors en (X, −Z).
//! player_model = "models/personnage.glb"
//! walk_clip = "marche"
//! idle_clip = "repos"
//! respawn_mode = "last_position"      # ou "spawn" : où réapparaît un joueur qui revient
//! client_budget_bytes_per_sec = 8000  # phase 35 : budget d'envoi par client (o/s)
//!
//! [lobby]                             # phase 37 : file d'attente, comptes, liste blanche…
//! queue_size = 256                    # (voir `se_lobby::LobbyConfig`)
//! # Phase 40 (facultatifs, lus par `se_deploy`) :
//! restart_schedule = ["04:00"]        # redémarrages quotidiens (HH:MM, UTC par défaut)
//! restart_utc_offset = "+01:00"       # écart fixe appliqué aux horaires (défaut : UTC)
//! restart_warning = 300               # durée du compte à rebours annoncé (s)
//! backup_every = 60                   # sauvegarde toutes les N minutes (0 = jamais)
//! backup_keep = 10                    # archives gardées (local + S3)
//! # Phase 41 : chiffrement netcode avec de vrais jetons de connexion (clé dans SE_NET_KEY,
//! # 64 caractères hexadécimaux, jamais dans le fichier).
//! secure = true
//!
//! [web]                               # phase 38 (Toile) : joueurs dans le navigateur
//! websocket_port = 5001               # 0 = désactivé
//! webtransport_port = 5002            # 0 = désactivé (certificat autosigné, 14 jours)
//! websocket_tls_proxy = false         # true si un proxy (Caddy, nginx) sert le WebSocket en wss://
//!
//! [smoothing]                         # phase 140 : fluidité sur mauvaise connexion
//! min_delay_ms = 100                  # retard d'affichage des autres, bonne connexion
//! max_delay_ms = 200                  # retard maximal quand gigue et pertes augmentent
//! extend_ms = 250                     # mouvement prolongé faute de nouvelles
//! ```

use std::net::IpAddr;
use std::path::{Path, PathBuf};

use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::NetError;
use crate::interpolation::SmoothingSettings;
use crate::movement::DEFAULT_PLAYER_SPEED;

/// Version actuelle du format `.seserver`.
pub const SERVER_CONFIG_VERSION: u32 = 1;
/// Noms reconnus d'abord dans un dossier de jeu ([`ServerConfig::find_in`]).
pub const SERVER_CONFIG_NAMES: [&str; 2] = ["server.seserver", "serveur.seserver"];
/// Extension des fichiers de configuration serveur.
pub const SERVER_CONFIG_EXTENSION: &str = "seserver";

/// Phase 38 (Toile) : accès des joueurs navigateur, en plus de l'UDP des joueurs PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebConfig {
    /// Port WebSocket (TCP), secours quand le navigateur n'a pas WebTransport ; 0 = fermé.
    #[serde(default)]
    pub websocket_port: u16,
    /// Port WebTransport (UDP, HTTP/3), avec un certificat autosigné dont l'empreinte est
    /// donnée au navigateur ; 0 = fermé.
    #[serde(default)]
    pub webtransport_port: u16,
    /// Le WebSocket est servi derrière un proxy qui termine le TLS (Caddy, nginx…) : les pages
    /// s'y connectent en `wss://` et considèrent le transport déjà chiffré. Le serveur doit le
    /// savoir pour parler le même netcode, sinon le navigateur ne lit pas la réponse du serveur
    /// et la connexion expire (`ConnectionRequestTimedOut`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub websocket_tls_proxy: bool,
}

impl WebConfig {
    /// Aucun accès navigateur.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Au moins un port ouvert.
    #[must_use]
    pub fn enabled(&self) -> bool {
        self.websocket_port != 0 || self.webtransport_port != 0
    }
}

/// Où réapparaît un joueur qui revient (reconnexion, redémarrage du serveur).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RespawnMode {
    /// À sa dernière position connue (session en mémoire ou base de données).
    #[default]
    LastPosition,
    /// Au point d'apparition du serveur.
    Spawn,
}

/// Contenu d'un fichier `.seserver`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerConfig {
    /// Version du format ([`SERVER_CONFIG_VERSION`]).
    pub version: u32,
    /// Nom affiché du serveur.
    #[serde(default = "ServerConfig::default_name")]
    pub name: String,
    /// Adresse d'écoute UDP.
    #[serde(default = "ServerConfig::default_bind")]
    pub bind: IpAddr,
    /// Port UDP.
    #[serde(default = "ServerConfig::default_port")]
    pub port: u16,
    /// Nombre maximal de joueurs connectés.
    #[serde(default = "ServerConfig::default_slots")]
    pub slots: usize,
    /// Fréquence logique (Hz).
    #[serde(default = "ServerConfig::default_tick_rate")]
    pub tick_rate: f64,
    /// Scène chargée au démarrage (relative au dossier du fichier).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<PathBuf>,
    /// Image des joueurs (relative au dossier d'assets des clients).
    #[serde(default = "ServerConfig::default_player_sprite")]
    pub player_sprite: String,
    /// Vitesse des joueurs (m/s).
    #[serde(default = "ServerConfig::default_player_speed")]
    pub player_speed: f32,
    /// Point d'apparition (m), vu de dessus : `[x, y]`. Dans un monde 3D, `y` va vers le fond,
    /// donc `z = -y` : `[10.0, 20.0]` fait naître les joueurs en x = 10, z = -20.
    #[serde(default)]
    pub spawn: Vec2,
    /// Adresses publiques supplémentaires (IP:port) par lesquelles les clients joignent le
    /// serveur (ex. IP publique derrière une box). `netcode` refuse un client qui vise une
    /// adresse non déclarée ; la boucle locale et l'IP du réseau local sont ajoutées seules.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub public_addresses: Vec<std::net::SocketAddr>,
    /// Taille des cellules de la zone d'intérêt (m).
    #[serde(default = "ServerConfig::default_cell_size")]
    pub aoi_cell_size: f32,
    /// Demi-taille de la zone où apparaissent et marchent les bots, autour de `spawn` (m).
    #[serde(default = "ServerConfig::default_bot_area")]
    pub bot_area: Vec2,
    /// Phase 18 : modèle `.glb` des joueurs et bots. S'il est donné, le monde est en 3D
    /// (avatars `Transform3d` + `Model3d` + `Animator`, physique `rapier3d`, instantanés 3D).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player_model: Option<String>,
    /// Animation jouée quand un avatar 3D marche.
    #[serde(default = "ServerConfig::default_walk_clip")]
    pub walk_clip: String,
    /// Animation jouée quand un avatar 3D est immobile.
    #[serde(default = "ServerConfig::default_idle_clip")]
    pub idle_clip: String,
    /// Où réapparaît un joueur qui revient : `"last_position"` (défaut) ou `"spawn"`.
    #[serde(default)]
    pub respawn_mode: RespawnMode,
    /// Budget d'envoi par client, en octets/s, surcoût des paquets compris (phase 35).
    /// Les entités les plus importantes passent d'abord quand il est atteint.
    #[serde(default = "ServerConfig::default_client_budget")]
    pub client_budget_bytes_per_sec: u32,
    /// Phase 37 : file d'attente, comptes, liste blanche, mot de passe, serveur maître,
    /// transport (section `[lobby]`).
    #[serde(default)]
    pub lobby: se_lobby::LobbyConfig,
    /// Phase 40 : redémarrages quotidiens planifiés (`"HH:MM"`, UTC sauf
    /// `restart_utc_offset`), validés au démarrage par `se_deploy::RestartSchedule`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub restart_schedule: Vec<String>,
    /// Écart UTC fixe des horaires (`"+01:00"`, vide = UTC).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub restart_utc_offset: String,
    /// Durée du compte à rebours avant un redémarrage planifié (s).
    #[serde(default = "ServerConfig::default_restart_warning")]
    pub restart_warning: u32,
    /// Sauvegarde automatique toutes les N minutes (0 = désactivée).
    #[serde(default)]
    pub backup_every: u32,
    /// Nombre d'archives de sauvegarde gardées (local et S3).
    #[serde(default = "ServerConfig::default_backup_keep")]
    pub backup_keep: usize,
    /// Phase 41 : mode sécurisé de netcode — paquets chiffrés et authentifiés
    /// (ChaCha20-Poly1305) avec des jetons de connexion signés par la clé du serveur
    /// (variable [`crate::NET_KEY_ENV`]). Sans jeton valide, un client ne peut pas entrer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub secure: bool,
    /// Phase 69 : apprentissage des mini IA pendant la partie (section
    /// `[brain_learning]`), désactivé par défaut.
    #[serde(default, skip_serializing_if = "BrainLearningConfig::is_default")]
    pub brain_learning: BrainLearningConfig,
    /// Phase 88 : mods imposés par le serveur (section `[mods]`), aucun par défaut.
    #[serde(default, skip_serializing_if = "ModsServerConfig::is_default")]
    pub mods: ModsServerConfig,
    /// Phase 38 (Toile) : ports WebSocket et WebTransport pour les joueurs dans le
    /// navigateur (section `[web]`), fermés par défaut.
    #[serde(default, skip_serializing_if = "WebConfig::is_default")]
    pub web: WebConfig,
    /// Phase 115 : personnage des joueurs et des bots (section `[character]` : `radius`,
    /// `height`, `step_height`, `max_slope`, `jump_height`, `view = "side"`…). Lu et vérifié
    /// par `se_walk` ; les champs absents gardent leur valeur par défaut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character: Option<serde_json::Value>,
    /// Phase 140 : fluidité des autres joueurs sur mauvaise connexion (section `[smoothing]`).
    #[serde(default, skip_serializing_if = "SmoothingSettings::is_default")]
    pub smoothing: SmoothingSettings,
    /// Phase 142 : ce que les joueurs gardent d'une connexion à l'autre (section
    /// `[player_save]`).
    #[serde(default, skip_serializing_if = "PlayerSave::is_default")]
    pub player_save: PlayerSave,
}

/// Composants de l'avatar sauvegardés avec le joueur (section `[player_save]`). Le réseau ne
/// connaît pas leur contenu : les noms sont vérifiés par le serveur de jeu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PlayerSave {
    /// Mis à l'abri dès qu'ils changent, avant que le joueur le voie : objets, argent,
    /// progression.
    pub keep: Vec<String>,
    /// Mis à l'abri une fois par seconde : états qui changent sans arrêt (minuteries, données
    /// des scripts).
    pub periodic: Vec<String>,
}

impl Default for PlayerSave {
    fn default() -> Self {
        let names = |list: &[&str]| list.iter().map(|n| (*n).to_owned()).collect();
        Self {
            keep: names(&["Inventory", "Wallet", "Skills", "QuestLog"]),
            periodic: names(&["Job", "CriminalRecord", "Data"]),
        }
    }
}

impl PlayerSave {
    /// `true` si rien n'a été réglé.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Phase 88 : section `[mods]` d'un `.seserver`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ModsServerConfig {
    /// Dossier des mods du serveur (relatif au `.seserver`) ; vide = serveur vanilla.
    pub dir: String,
    /// Miroirs et CDN (URL de base servant les mêmes fichiers par hash), essayés après le
    /// serveur d'assets.
    pub mirrors: Vec<String>,
    /// Mods client optionnels autorisés : `"auteur.mod@sha256:<hex>"`.
    pub client_whitelist: Vec<String>,
    /// Partie classée : aucun mod client accepté.
    pub ranked: bool,
    /// N'accepte que des mods signés et vérifiés (défaut : oui).
    pub verified_only: bool,
    /// Permissions accordées aux scripts serveur des mods (`entities`, `net_events`…).
    pub permissions: Vec<String>,
    /// Hooks ouverts aux mods.
    pub hooks: Vec<String>,
}

impl Default for ModsServerConfig {
    fn default() -> Self {
        Self {
            dir: String::new(),
            mirrors: Vec::new(),
            client_whitelist: Vec::new(),
            ranked: false,
            verified_only: true,
            permissions: Vec::new(),
            hooks: Vec::new(),
        }
    }
}

impl ModsServerConfig {
    /// `true` si la section a ses valeurs par défaut.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Section `[brain_learning]` d'un `.seserver` (phase 69) : apprentissage borné des
/// cerveaux pendant la partie. Désactivé par défaut ; le serveur la traduit en réglages
/// `se_brain::online::OnlineLearning`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BrainLearningConfig {
    /// Actif ?
    pub enabled: bool,
    /// Cerveaux autorisés à apprendre (chemins `.sebrain` relatifs aux ressources).
    pub brains: Vec<String>,
    /// Budget CPU moyen par tick (ms) ; dépassé, l'apprentissage se met en pause.
    pub cpu_budget_ms: f32,
    /// Écart maximal des poids au cerveau gelé (0,15 = 15 %).
    pub max_change: f32,
    /// Durée d'une fenêtre d'essai (s de jeu).
    pub window_s: f32,
}

impl Default for BrainLearningConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            brains: Vec::new(),
            cpu_budget_ms: 0.5,
            max_change: 0.15,
            window_s: 30.0,
        }
    }
}

impl BrainLearningConfig {
    /// Réglages par défaut (section omise à l'écriture) ?
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            version: SERVER_CONFIG_VERSION,
            name: Self::default_name(),
            bind: Self::default_bind(),
            port: Self::default_port(),
            slots: Self::default_slots(),
            tick_rate: Self::default_tick_rate(),
            scene: None,
            player_sprite: Self::default_player_sprite(),
            player_speed: Self::default_player_speed(),
            spawn: Vec2::ZERO,
            public_addresses: Vec::new(),
            aoi_cell_size: Self::default_cell_size(),
            bot_area: Self::default_bot_area(),
            player_model: None,
            walk_clip: Self::default_walk_clip(),
            idle_clip: Self::default_idle_clip(),
            respawn_mode: RespawnMode::default(),
            client_budget_bytes_per_sec: Self::default_client_budget(),
            lobby: se_lobby::LobbyConfig::default(),
            restart_schedule: Vec::new(),
            restart_utc_offset: String::new(),
            restart_warning: Self::default_restart_warning(),
            backup_every: 0,
            backup_keep: Self::default_backup_keep(),
            secure: false,
            brain_learning: BrainLearningConfig::default(),
            mods: ModsServerConfig::default(),
            web: WebConfig::default(),
            character: None,
            smoothing: SmoothingSettings::default(),
            player_save: PlayerSave::default(),
        }
    }
}

impl ServerConfig {
    fn default_name() -> String {
        "Serveur SimpleEngine".into()
    }
    fn default_bind() -> IpAddr {
        IpAddr::from([0, 0, 0, 0])
    }
    fn default_port() -> u16 {
        5000
    }
    fn default_slots() -> usize {
        64
    }
    fn default_tick_rate() -> f64 {
        se_core::DEFAULT_TICK_RATE
    }
    fn default_player_sprite() -> String {
        "test/smiley_16.png".into()
    }
    fn default_player_speed() -> f32 {
        DEFAULT_PLAYER_SPEED
    }
    fn default_cell_size() -> f32 {
        crate::aoi::DEFAULT_CELL_SIZE
    }
    fn default_bot_area() -> Vec2 {
        Vec2::splat(500.0)
    }
    fn default_client_budget() -> u32 {
        crate::bandwidth::DEFAULT_CLIENT_BUDGET
    }
    fn default_walk_clip() -> String {
        "marche".into()
    }
    fn default_idle_clip() -> String {
        "repos".into()
    }

    /// `true` si les avatars sont des modèles 3D (`player_model` donné).
    #[must_use]
    pub fn is_3d(&self) -> bool {
        self.player_model.is_some()
    }
    fn default_restart_warning() -> u32 {
        300
    }
    fn default_backup_keep() -> usize {
        10
    }

    /// Lit et valide un texte `.seserver`.
    ///
    /// # Errors
    /// [`NetError::Config`] : TOML invalide, champ inconnu, version non gérée, valeur hors
    /// limites.
    pub fn from_toml(text: &str, path_for_errors: &str) -> Result<Self, NetError> {
        let err = |reason: String| NetError::Config {
            path: path_for_errors.to_owned(),
            reason,
        };
        let config: Self = toml::from_str(text).map_err(|e| err(e.to_string()))?;
        if config.version != SERVER_CONFIG_VERSION {
            return Err(err(format!(
                "version {} non gérée ; version attendue : {SERVER_CONFIG_VERSION}",
                config.version
            )));
        }
        if !(1.0..=1000.0).contains(&config.tick_rate) {
            return Err(err(format!(
                "tick_rate = {} hors limites (1 à 1000 Hz)",
                config.tick_rate
            )));
        }
        if !(1.0..=10_000.0).contains(&config.aoi_cell_size) {
            return Err(err(format!(
                "aoi_cell_size = {} hors limites (1 à 10 000 m)",
                config.aoi_cell_size
            )));
        }
        let budgets = crate::bandwidth::MIN_CLIENT_BUDGET..=crate::bandwidth::MAX_CLIENT_BUDGET;
        if !budgets.contains(&config.client_budget_bytes_per_sec) {
            return Err(err(format!(
                "client_budget_bytes_per_sec = {} hors limites ({} à {} octets/s)",
                config.client_budget_bytes_per_sec,
                budgets.start(),
                budgets.end()
            )));
        }
        if config.restart_warning > 3600 {
            return Err(err(format!(
                "restart_warning = {} hors limites (0 à 3600 s)",
                config.restart_warning
            )));
        }
        if config.backup_keep == 0 {
            return Err(err("backup_keep = 0 : garder au moins 1 archive".to_owned()));
        }
        if config.slots == 0 || config.slots > 4096 {
            return Err(err(format!(
                "slots = {} hors limites (1 à 4096)",
                config.slots
            )));
        }
        config
            .smoothing
            .check()
            .map_err(|e| err(format!("[smoothing] {e}")))?;
        config.lobby.validate().map_err(|e| err(e.to_string()))?;
        Ok(config)
    }

    /// Charge un fichier `.seserver` ; le champ `scene` devient relatif au dossier du fichier.
    ///
    /// # Errors
    /// [`NetError::Config`] si le fichier est illisible ou invalide.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, NetError> {
        let path = path.as_ref();
        let shown = path.display().to_string();
        let text =
            se_core::read_text(path, "un fichier .seserver").map_err(|e| NetError::Config {
                path: shown.clone(),
                reason: format!("lecture impossible : {e}"),
            })?;
        let mut config = Self::from_toml(&text, &shown)?;
        if let (Some(scene), Some(dir)) = (&config.scene, path.parent())
            && scene.is_relative()
        {
            config.scene = Some(dir.join(scene));
        }
        if let (Some(list), Some(dir)) = (&config.lobby.whitelist, path.parent())
            && list.is_relative()
        {
            config.lobby.whitelist = Some(dir.join(list));
        }
        Ok(config)
    }

    /// Fichier `.seserver` d'un dossier de jeu : `server.seserver`, sinon `serveur.seserver`,
    /// sinon le seul présent.
    ///
    /// # Errors
    /// [`NetError::Config`] : dossier illisible, aucun `.seserver`, ou plusieurs sans nom connu.
    pub fn find_in(dir: &Path) -> Result<PathBuf, NetError> {
        let err = |reason: String| NetError::Config {
            path: dir.display().to_string(),
            reason,
        };
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .map_err(|e| err(format!("dossier du jeu illisible : {e}")))?
            .flatten()
            .filter(|e| e.path().is_file())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        let configs: Vec<&String> = names.iter().filter(|n| n.ends_with(".seserver")).collect();
        let known = SERVER_CONFIG_NAMES
            .iter()
            .find(|known| configs.iter().any(|n| n == *known));
        match (known, configs.as_slice()) {
            (Some(name), _) => Ok(dir.join(name)),
            (None, [only]) => Ok(dir.join(only)),
            (None, []) => Err(err(format!(
                "aucun fichier .seserver, ce jeu n'a pas encore de partie en ligne ; dans \
                 l'éditeur, « Rendre jouable à plusieurs » (outil make_multiplayer) le crée ; \
                 fichiers présents : {}",
                if names.is_empty() {
                    "aucun".to_owned()
                } else {
                    names.join(", ")
                }
            ))),
            (None, several) => Err(err(format!(
                "plusieurs .seserver ({}) : nommer « {} » celui à lancer",
                several
                    .iter()
                    .map(|n| n.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                SERVER_CONFIG_NAMES[1]
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_folder_gives_its_server_file() {
        let dir = std::env::temp_dir().join(format!("se_seserver_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let put = |name: &str| std::fs::write(dir.join(name), "version = 1").unwrap();
        put("carte.sescene");
        let e = ServerConfig::find_in(&dir).unwrap_err().to_string();
        assert!(
            e.contains("make_multiplayer") && e.contains("carte.sescene"),
            "{e}"
        );
        put("duel.seserver");
        assert_eq!(
            ServerConfig::find_in(&dir).unwrap(),
            dir.join("duel.seserver")
        );
        put("course.seserver");
        let e = ServerConfig::find_in(&dir).unwrap_err().to_string();
        assert!(e.contains("course.seserver, duel.seserver"), "{e}");
        put("serveur.seserver");
        assert_eq!(
            ServerConfig::find_in(&dir).unwrap(),
            dir.join("serveur.seserver")
        );
        put("server.seserver");
        assert_eq!(
            ServerConfig::find_in(&dir).unwrap(),
            dir.join("server.seserver")
        );
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(ServerConfig::find_in(&dir).is_err());
    }

    #[test]
    fn web_section_knows_the_tls_proxy() {
        let config = ServerConfig::from_toml(
            "version = 1\n[web]\nwebsocket_port = 5001\nwebsocket_tls_proxy = true",
            "a.seserver",
        )
        .unwrap();
        assert!(config.web.enabled() && config.web.websocket_tls_proxy);
        let plain =
            ServerConfig::from_toml("version = 1\n[web]\nwebsocket_port = 5001", "a").unwrap();
        assert!(!plain.web.websocket_tls_proxy, "sans proxy par défaut");
    }

    #[test]
    fn defaults_and_errors() {
        let config = ServerConfig::from_toml("version = 1\nport = 6000", "a.seserver").unwrap();
        assert_eq!(config.port, 6000);
        assert_eq!(config.slots, 64);
        assert_eq!(config.tick_rate, 20.0);
        assert_eq!(config.client_budget_bytes_per_sec, 8000);
        let err = ServerConfig::from_toml(
            "version = 1\nclient_budget_bytes_per_sec = 10",
            "a.seserver",
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("2000"), "{err}");
        let err = ServerConfig::from_toml("version = 2", "a.seserver")
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("version 2") && err.contains("a.seserver"),
            "{err}"
        );
        let err = ServerConfig::from_toml("version = 1\nprot = 1", "a.seserver")
            .unwrap_err()
            .to_string();
        assert!(err.contains("prot"), "{err}");
    }

    #[test]
    fn phase40_fields() {
        let config = ServerConfig::from_toml("version = 1", "a.seserver").unwrap();
        assert!(config.restart_schedule.is_empty());
        assert_eq!(
            (
                config.restart_warning,
                config.backup_every,
                config.backup_keep
            ),
            (300, 0, 10)
        );
        let config = ServerConfig::from_toml(
            "version = 1\nrestart_schedule = [\"04:00\", \"16:00\"]\nrestart_utc_offset = \"+01:00\"\nbackup_every = 60",
            "a.seserver",
        )
        .unwrap();
        assert_eq!(config.restart_schedule, ["04:00", "16:00"]);
        assert_eq!(config.backup_every, 60);
        let err = ServerConfig::from_toml("version = 1\nbackup_keep = 0", "a.seserver")
            .unwrap_err()
            .to_string();
        assert!(err.contains("backup_keep"), "{err}");
    }

    #[test]
    fn respawn_mode() {
        let config = ServerConfig::from_toml("version = 1", "a.seserver").unwrap();
        assert_eq!(config.respawn_mode, RespawnMode::LastPosition);
        let config =
            ServerConfig::from_toml("version = 1\nrespawn_mode = \"spawn\"", "a.seserver").unwrap();
        assert_eq!(config.respawn_mode, RespawnMode::Spawn);
        let err = ServerConfig::from_toml("version = 1\nrespawn_mode = \"ici\"", "a.seserver")
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("last_position") && err.contains("spawn"),
            "{err}"
        );
    }
}
