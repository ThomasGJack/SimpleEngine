//! Section `[lobby]` du fichier `.seserver`.
//!
//! ```toml
//! [lobby]
//! queue_size = 256                    # places en file d'attente quand le serveur est plein
//! accounts = ["dev", "discord"]       # fournisseurs acceptés (steam : feature `steam`)
//! whitelist = "whitelist.toml"        # liste blanche (relative au .seserver), optionnelle
//! priority = ["steam:76561198000000000"]  # comptes qui passent devant dans la file
//! password = "secret"                 # mot de passe d'entrée, optionnel
//! master = "http://127.0.0.1:7800"    # serveur maître (liste de serveurs), optionnel
//! heartbeat_secs = 10
//! tags = ["rp", "fr"]
//! region = "eu"
//! game = "demo"
//! transport = "udp"                   # ou "steam_relay", "both"
//! ```

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::account::{AccountId, Accounts, DevProvider};
use crate::discord::DiscordProvider;
use crate::http::{HttpClient, UreqHttp};
use crate::steam::{STEAM_TEST_APP_ID, SteamWebApiProvider};
use crate::relay::TransportKind;
use crate::LobbyError;

/// Configuration du lobby d'un serveur de jeu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LobbyConfig {
    /// Places en file d'attente (0 = refus direct quand c'est plein).
    #[serde(default = "LobbyConfig::default_queue_size")]
    pub queue_size: usize,
    /// Fournisseurs de comptes acceptés (`dev`, `discord`, `steam`). Vide : pas de comptes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accounts: Vec<String>,
    /// Fichier de liste blanche (TOML versionné).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whitelist: Option<PathBuf>,
    /// Comptes prioritaires dans la file (admins, soutiens…).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub priority: Vec<AccountId>,
    /// Mot de passe d'entrée.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    /// URL du serveur maître.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub master: Option<String>,
    /// Intervalle des battements de cœur (s).
    #[serde(default = "LobbyConfig::default_heartbeat")]
    pub heartbeat_secs: u64,
    /// Étiquettes affichées dans la liste.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Région.
    #[serde(default)]
    pub region: String,
    /// Jeu.
    #[serde(default)]
    pub game: String,
    /// Transport.
    #[serde(default)]
    pub transport: TransportKind,
}

impl Default for LobbyConfig {
    fn default() -> Self {
        Self {
            queue_size: Self::default_queue_size(),
            accounts: Vec::new(),
            whitelist: None,
            priority: Vec::new(),
            password: None,
            master: None,
            heartbeat_secs: Self::default_heartbeat(),
            tags: Vec::new(),
            region: String::new(),
            game: String::new(),
            transport: TransportKind::Udp,
        }
    }
}

/// Fournisseurs de comptes connus.
pub const KNOWN_PROVIDERS: [&str; 3] = ["dev", "discord", "steam"];

impl LobbyConfig {
    fn default_queue_size() -> usize {
        256
    }
    fn default_heartbeat() -> u64 {
        10
    }

    /// Valide la configuration.
    ///
    /// # Errors
    /// [`LobbyError::Config`] : fournisseur inconnu, intervalle nul, file trop grande.
    pub fn validate(&self) -> Result<(), LobbyError> {
        for p in &self.accounts {
            if !KNOWN_PROVIDERS.contains(&p.as_str()) {
                return Err(LobbyError::Config(format!(
                    "fournisseur de comptes « {p} » inconnu ; fournisseurs : {}",
                    KNOWN_PROVIDERS.join(", ")
                )));
            }
        }
        if self.heartbeat_secs == 0 {
            return Err(LobbyError::Config("heartbeat_secs doit être ≥ 1".into()));
        }
        if self.queue_size > 100_000 {
            return Err(LobbyError::Config(format!(
                "queue_size = {} trop grand (100000 au plus)",
                self.queue_size
            )));
        }
        Ok(())
    }

    /// Vrai si le compte est prioritaire.
    #[must_use]
    pub fn is_priority(&self, account: Option<&AccountId>) -> bool {
        account.is_some_and(|a| self.priority.contains(a))
    }
}

/// Variable d'environnement : secret partagé du fournisseur `dev` (optionnel).
pub const DEV_SECRET_ENV: &str = "SE_DEV_ACCOUNT_SECRET";
/// Variable d'environnement : clé d'API Web Steam (éditeur) pour le fournisseur `steam`.
pub const STEAM_KEY_ENV: &str = "SE_STEAM_WEB_API_KEY";
/// Variable d'environnement : App ID Steam (480 par défaut, Spacewar).
pub const STEAM_APP_ENV: &str = "SE_STEAM_APP_ID";

/// Construit les fournisseurs nommés dans `[lobby] accounts`.
///
/// - `dev` : [`DevProvider`] (secret dans `SE_DEV_ACCOUNT_SECRET` s'il est défini) ;
/// - `discord` : [`DiscordProvider`] (`GET /users/@me`, feature `https` pour le vrai Discord) ;
/// - `steam` : [`SteamWebApiProvider`] avec `SE_STEAM_WEB_API_KEY` et `SE_STEAM_APP_ID`
///   (480 par défaut). Avec le SDK, remplacer par `SteamworksProvider` (feature `steam`).
///
/// # Errors
/// [`LobbyError::Config`] : fournisseur inconnu, clé Steam absente.
pub fn build_accounts(names: &[String]) -> Result<Accounts, LobbyError> {
    let http: Arc<dyn HttpClient> = Arc::new(UreqHttp::default());
    let mut accounts = Accounts::new();
    for name in names {
        match name.as_str() {
            "dev" => match std::env::var(DEV_SECRET_ENV) {
                Ok(secret) if !secret.is_empty() => {
                    accounts.add(Box::new(DevProvider::with_secret(secret)));
                }
                _ => accounts.add(Box::new(DevProvider::new())),
            },
            "discord" => accounts.add(Box::new(DiscordProvider::new(Arc::clone(&http)))),
            "steam" => {
                let key = std::env::var(STEAM_KEY_ENV).map_err(|_| {
                    LobbyError::Config(format!(
                        "fournisseur steam : variable {STEAM_KEY_ENV} absente (clé d'API Web d'éditeur) ; ou branche `SteamworksProvider` (feature `steam`) avec `NetServer::set_accounts`"
                    ))
                })?;
                let app_id = std::env::var(STEAM_APP_ENV)
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(STEAM_TEST_APP_ID);
                accounts.add(Box::new(SteamWebApiProvider::new(
                    Arc::clone(&http),
                    key,
                    app_id,
                )));
            }
            other => {
                return Err(LobbyError::Config(format!(
                    "fournisseur de comptes « {other} » inconnu ; fournisseurs : {}",
                    KNOWN_PROVIDERS.join(", ")
                )));
            }
        }
    }
    Ok(accounts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_validate() {
        let c: LobbyConfig = toml::from_str(
            "queue_size = 10\naccounts = [\"dev\"]\npriority = [\"dev:admin\"]\ntransport = \"both\"",
        )
        .unwrap();
        assert_eq!(c.queue_size, 10);
        assert!(c.is_priority(Some(&AccountId::parse("dev:admin").unwrap())));
        assert!(c.validate().is_ok());
        let bad: LobbyConfig = toml::from_str("accounts = [\"github\"]").unwrap();
        let err = bad.validate().unwrap_err().to_string();
        assert!(err.contains("dev, discord, steam"), "{err}");
        assert!(toml::from_str::<LobbyConfig>("priority = [\"nope\"]").is_err());
        assert!(toml::from_str::<LobbyConfig>("typo = 1").is_err());
    }
}
