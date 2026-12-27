//! Adresse d'un relais, telle qu'elle s'écrit dans un projet.

use std::fmt;
use std::str::FromStr;

use crate::InviteError;
use crate::crypto::PublicKey;
use crate::wire::{key_from_hex, key_to_hex};

/// Port habituel d'un relais.
pub const RELAY_PORT: u16 = 4_700;
/// Variable d'environnement qui remplace le relais du projet (essais, relais personnel).
pub const RELAY_ENV: &str = "SE_RELAY";
const SCHEME: &str = "serelais://";

/// Relais : nom, port, clé publique, et page WebSocket pour les navigateurs et les réseaux qui
/// bloquent l'UDP. `serelais://nom:port/CLÉ` ou `serelais://nom:port/CLÉ?web=wss://nom/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayAddress {
    /// Nom de domaine ou adresse IP.
    pub host: String,
    /// Port UDP.
    pub port: u16,
    /// Clé du relais : personne ne peut se faire passer pour lui.
    pub key: PublicKey,
    /// Adresse WebSocket. Absente : `ws://nom:port/`.
    pub web: Option<String>,
}

impl RelayAddress {
    /// Adresse WebSocket à utiliser.
    #[must_use]
    pub fn web_url(&self) -> String {
        self.web
            .clone()
            .unwrap_or_else(|| format!("ws://{}:{}/", self.host, self.port))
    }

    /// Relais de [`RELAY_ENV`], sinon `project` (réglage `[multiplayer] relay` du jeu).
    ///
    /// # Errors
    /// Adresse mal écrite.
    #[cfg(not(target_family = "wasm"))]
    pub fn choose(project: Option<&str>) -> Result<Option<Self>, InviteError> {
        let set = std::env::var(RELAY_ENV).ok();
        set.as_deref()
            .or(project)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::parse)
            .transpose()
    }
}

impl fmt::Display for RelayAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let key = key_to_hex(&self.key.0);
        write!(f, "{SCHEME}{}:{}/{key}", self.host, self.port)?;
        match &self.web {
            Some(web) => write!(f, "?web={web}"),
            None => Ok(()),
        }
    }
}

impl FromStr for RelayAddress {
    type Err = InviteError;

    fn from_str(text: &str) -> Result<Self, InviteError> {
        let bad = |reason: &str| InviteError::BadRelay {
            address: text.chars().take(120).collect(),
            reason: reason.to_owned(),
        };
        let rest = text
            .trim()
            .strip_prefix(SCHEME)
            .ok_or_else(|| bad("elle doit commencer par serelais://"))?;
        let (place, after) = rest.split_once('/').ok_or_else(|| bad("la clé manque"))?;
        let (key, web) = match after.split_once("?web=") {
            Some((key, web)) => (key, Some(web)),
            None => (after, None),
        };
        let key = key_from_hex(key.trim_end_matches('/'))
            .map(PublicKey)
            .ok_or_else(|| bad("la clé doit avoir 64 chiffres hexadécimaux"))?;
        let (host, port) = match place.rsplit_once(':') {
            Some((host, port)) if !port.contains(']') => {
                let port = port.parse().ok().filter(|p| *p != 0);
                (host, port.ok_or_else(|| bad("port invalide"))?)
            }
            _ => (place, RELAY_PORT),
        };
        if host.is_empty() {
            return Err(bad("le nom du relais manque"));
        }
        if web.is_some_and(|w| !w.starts_with("wss://") && !w.starts_with("ws://")) {
            return Err(bad("l'adresse web doit commencer par wss:// ou ws://"));
        }
        Ok(Self {
            host: host.to_owned(),
            port,
            key,
            web: web.map(str::to_owned),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relay_address_is_read_back() {
        let key = "0123456789abcdef".repeat(4);
        for text in [
            format!("serelais://relais.exemple.fr:4700/{key}"),
            format!("serelais://[::1]:4701/{key}"),
            format!("serelais://relais.exemple.fr:4700/{key}?web=wss://relais.exemple.fr/"),
        ] {
            let address: RelayAddress = text.parse().unwrap();
            assert_eq!(address.to_string(), text);
        }
        let short: RelayAddress = format!("serelais://exemple.fr/{key}").parse().unwrap();
        assert_eq!(short.port, RELAY_PORT);
        assert_eq!(short.web_url(), "ws://exemple.fr:4700/");
    }

    #[test]
    fn a_bad_relay_address_says_why() {
        let key = "0".repeat(64);
        for (text, why) in [
            ("exemple.fr:4700".to_owned(), "serelais://"),
            ("serelais://exemple.fr:4700".to_owned(), "clé manque"),
            ("serelais://exemple.fr:4700/12".to_owned(), "64 chiffres"),
            (format!("serelais://exemple.fr:x/{key}"), "port"),
            (format!("serelais://:1/{key}"), "nom"),
            (format!("serelais://a:1/{key}?web=http://a"), "wss://"),
        ] {
            let error = text.parse::<RelayAddress>().unwrap_err().to_string();
            assert!(error.contains(why), "{error}");
        }
    }
}
