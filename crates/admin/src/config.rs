//! Fichier `admin.toml` du serveur (phase 39).
//!
//! ```toml
//! version = 1
//! history_interval = 5      # secondes entre deux états gardés par joueur (rollback)
//! history_keep = 360        # états gardés par joueur (360 × 5 s = 30 min)
//! tick_alert_ms = 25.0      # alerte Discord si le tick moyen dépasse ce seuil
//!
//! [web]
//! port = 7900               # console web d'admin, 127.0.0.1 seulement ; 0 = désactivée
//!
//! [discord]
//! webhook_env = "SE_DISCORD_WEBHOOK"   # variable d'environnement contenant l'URL
//!
//! [[admins]]
//! name = "Thomas"           # nom du joueur en jeu (panneau) et de l'utilisateur web
//! role = "owner"
//! token_sha256 = "…"        # empreinte du jeton : `server --hash-admin-token JETON`
//!
//! [anticheat]               # phase 41 (voir se_admin::guard, tout est facultatif)
//! teleport_distance = 8.0
//! bounds = [-600.0, -600.0, 600.0, 600.0]
//! ban_after = 3
//!
//! [moderation]              # phase 41 (voir se_admin::moderation)
//! messages_per_window = 5
//! window_seconds = 10.0
//!
//! [[roles]]                 # rôles en plus des rôles intégrés (owner, admin, moderator, support)
//! name = "animateur"
//! permissions = ["view", "announce"]
//! ```
//!
//! Aucun jeton en clair dans le fichier : seulement son empreinte SHA-256.

use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::AdminError;
use crate::guard::GuardSettings;
use crate::moderation::ModerationSettings;
use crate::roles::{AdminPermission, Role};

/// Version du format `admin.toml`.
pub const ADMIN_CONFIG_VERSION: u32 = 1;

/// Empreinte SHA-256 (hexadécimal) d'un jeton d'administrateur.
#[must_use]
pub fn hash_token(token: &str) -> String {
    Sha256::digest(token.trim().as_bytes())
        .iter()
        .fold(String::with_capacity(64), |mut out, b| {
            use std::fmt::Write;
            let _ = write!(out, "{b:02x}");
            out
        })
}

/// Un administrateur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdminUser {
    /// Nom (joueur en jeu et utilisateur web).
    pub name: String,
    /// Rôle.
    pub role: String,
    /// Empreinte du jeton ([`hash_token`]).
    pub token_sha256: String,
}

/// Console web.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebSettings {
    /// Port HTTP sur 127.0.0.1 (0 = console désactivée).
    #[serde(default = "WebSettings::default_port")]
    pub port: u16,
}

impl WebSettings {
    fn default_port() -> u16 {
        7900
    }
}

impl Default for WebSettings {
    fn default() -> Self {
        Self {
            port: Self::default_port(),
        }
    }
}

/// Alertes Discord.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscordSettings {
    /// Variable d'environnement qui contient l'URL du webhook (jamais l'URL elle-même).
    #[serde(default = "DiscordSettings::default_env")]
    pub webhook_env: String,
}

impl DiscordSettings {
    fn default_env() -> String {
        "SE_DISCORD_WEBHOOK".into()
    }
}

impl Default for DiscordSettings {
    fn default() -> Self {
        Self {
            webhook_env: Self::default_env(),
        }
    }
}

/// Contenu de `admin.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdminConfig {
    /// [`ADMIN_CONFIG_VERSION`].
    pub version: u32,
    /// Secondes entre deux états gardés par joueur.
    #[serde(default = "AdminConfig::default_interval")]
    pub history_interval: u32,
    /// États gardés par joueur.
    #[serde(default = "AdminConfig::default_keep")]
    pub history_keep: usize,
    /// Seuil d'alerte du tick moyen (ms).
    #[serde(default = "AdminConfig::default_tick_alert")]
    pub tick_alert_ms: f64,
    /// Console web.
    #[serde(default)]
    pub web: WebSettings,
    /// Alertes Discord.
    #[serde(default)]
    pub discord: DiscordSettings,
    /// Administrateurs.
    #[serde(default)]
    pub admins: Vec<AdminUser>,
    /// Rôles ajoutés aux rôles intégrés.
    #[serde(default)]
    pub roles: Vec<Role>,
    /// Anti-triche (phase 41).
    #[serde(default)]
    pub anticheat: GuardSettings,
    /// Modération du chat (phase 41).
    #[serde(default)]
    pub moderation: ModerationSettings,
}

impl Default for AdminConfig {
    fn default() -> Self {
        Self {
            version: ADMIN_CONFIG_VERSION,
            history_interval: Self::default_interval(),
            history_keep: Self::default_keep(),
            tick_alert_ms: Self::default_tick_alert(),
            web: WebSettings::default(),
            discord: DiscordSettings::default(),
            admins: Vec::new(),
            roles: Vec::new(),
            anticheat: GuardSettings::default(),
            moderation: ModerationSettings::default(),
        }
    }
}

impl AdminConfig {
    fn default_interval() -> u32 {
        5
    }
    fn default_keep() -> usize {
        360
    }
    fn default_tick_alert() -> f64 {
        25.0
    }

    /// Lit et valide un texte `admin.toml`.
    ///
    /// # Errors
    /// TOML invalide, version inconnue, rôle inconnu, empreinte mal formée.
    pub fn from_toml(text: &str, path: &str) -> Result<Self, AdminError> {
        let err = |reason: String| AdminError::Config {
            path: path.to_owned(),
            reason,
        };
        let config: Self = toml::from_str(text).map_err(|e| err(e.to_string()))?;
        if config.version != ADMIN_CONFIG_VERSION {
            return Err(err(format!(
                "version {} non gérée (version attendue : {ADMIN_CONFIG_VERSION})",
                config.version
            )));
        }
        if config.history_interval == 0 || config.history_keep == 0 {
            return Err(err(
                "history_interval et history_keep doivent valoir au moins 1".into(),
            ));
        }
        for admin in &config.admins {
            if config.role(&admin.role).is_none() {
                return Err(err(format!(
                    "administrateur « {} » : rôle « {} » inconnu ; rôles : {}",
                    admin.name,
                    admin.role,
                    config.role_names().join(", ")
                )));
            }
            let hex = admin.token_sha256.len() == 64
                && admin.token_sha256.chars().all(|c| c.is_ascii_hexdigit());
            if !hex {
                return Err(err(format!(
                    "administrateur « {} » : token_sha256 doit être une empreinte SHA-256 \
                     (64 caractères hexadécimaux, `server --hash-admin-token JETON`)",
                    admin.name
                )));
            }
        }
        Ok(config)
    }

    /// Lit `path` ; fichier absent = configuration par défaut (aucun administrateur).
    ///
    /// # Errors
    /// Fichier illisible ou invalide.
    pub fn load_or_default(path: &Path) -> Result<Self, AdminError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_toml(&text, &path.display().to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(AdminError::io(path, &e)),
        }
    }

    /// Rôle par nom (intégrés puis ajoutés ; un rôle ajouté remplace un intégré du même nom).
    #[must_use]
    pub fn role(&self, name: &str) -> Option<Role> {
        self.roles
            .iter()
            .find(|r| r.name == name)
            .cloned()
            .or_else(|| Role::builtin().into_iter().find(|r| r.name == name))
    }

    /// Noms de tous les rôles.
    #[must_use]
    pub fn role_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Role::builtin().into_iter().map(|r| r.name).collect();
        for r in &self.roles {
            if !names.contains(&r.name) {
                names.push(r.name.clone());
            }
        }
        names
    }

    /// Administrateur dont le jeton correspond.
    #[must_use]
    pub fn authenticate(&self, token: &str) -> Option<&AdminUser> {
        if token.trim().is_empty() {
            return None;
        }
        let hash = hash_token(token);
        self.admins.iter().find(|a| a.token_sha256 == hash)
    }

    /// `true` si `user` a la permission `permission`.
    #[must_use]
    pub fn allows(&self, user: &AdminUser, permission: AdminPermission) -> bool {
        self.role(&user.role).is_some_and(|r| r.allows(permission))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_authenticate() {
        let hash = hash_token("secret");
        let text = format!(
            "version = 1\n[[admins]]\nname = \"Thomas\"\nrole = \"owner\"\ntoken_sha256 = \"{hash}\"\n\
             [[admins]]\nname = \"Modo\"\nrole = \"moderator\"\ntoken_sha256 = \"{}\"\n",
            hash_token("m")
        );
        let config = AdminConfig::from_toml(&text, "admin.toml").unwrap();
        let thomas = config.authenticate("secret").unwrap();
        assert_eq!(thomas.name, "Thomas");
        assert!(config.allows(thomas, AdminPermission::Ban));
        let modo = config.authenticate("m").unwrap();
        assert!(!config.allows(modo, AdminPermission::Ban));
        assert!(config.authenticate("faux").is_none());
        assert!(config.authenticate("").is_none());
    }

    #[test]
    fn errors_are_explicit() {
        let e = AdminConfig::from_toml(
            "version = 1\n[[admins]]\nname = \"a\"\nrole = \"chef\"\ntoken_sha256 = \"x\"\n",
            "admin.toml",
        )
        .unwrap_err()
        .to_string();
        assert!(e.contains("rôle « chef » inconnu"), "{e}");
        assert!(e.contains("moderator"), "{e}");
        let e = AdminConfig::from_toml("version = 9", "admin.toml")
            .unwrap_err()
            .to_string();
        assert!(e.contains("version 9"), "{e}");
    }
}
