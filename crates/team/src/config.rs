//! `equipe.toml` : réglages de l'installation, à côté des données.

use std::net::IpAddr;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{DEFAULT_PORT, TeamError};

/// Nom du fichier de réglages.
pub const CONFIG_FILE: &str = "equipe.toml";

/// Chiffrement de la connexion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TlsMode {
    /// Certificat public gratuit (Let's Encrypt) si l'adresse et le port le permettent, et
    /// certificat du serveur en attendant.
    #[default]
    Auto,
    /// Certificat du serveur seulement (réseau privé).
    Interne,
}

/// Réglages de l'installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct TeamConfig {
    /// Version du fichier.
    pub version: u32,
    /// Adresse publique : IP ou nom de domaine, sans port. Vide : seulement connue du réseau.
    pub address: String,
    /// Adresse d'écoute.
    pub bind: IpAddr,
    /// Port TCP.
    pub port: u16,
    /// Port vu de l'extérieur, s'il est redirigé (0 : le même).
    pub public_port: u16,
    /// Un serveur web de cette machine (Caddy, nginx) tient le port 443 et transmet les demandes :
    /// l'adresse de chaque personne est alors celle qu'il donne (`X-Forwarded-For`), et le
    /// certificat public est le sien.
    pub behind_proxy: bool,
    /// Chiffrement.
    pub tls: TlsMode,
    /// Autorité de certification (ACME).
    pub acme_directory: String,
    /// Certificat racine de cette autorité (essais).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acme_root: Option<String>,
    /// Ports UDP des serveurs de test, du premier au dernier ; `[0, 0]` : aucun.
    pub trial_ports: (u16, u16),
    /// Serveur de jeu à lancer, s'il n'est pas à côté du serveur d'équipe.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_server: Option<std::path::PathBuf>,
    /// Dossier du client navigateur des démos, s'il n'est pas dans `web/` à côté du serveur
    /// d'équipe.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_client: Option<std::path::PathBuf>,
}

impl Default for TeamConfig {
    fn default() -> Self {
        Self {
            version: 1,
            address: String::new(),
            bind: IpAddr::from([0, 0, 0, 0]),
            port: DEFAULT_PORT,
            public_port: 0,
            behind_proxy: false,
            tls: TlsMode::Auto,
            acme_directory: "https://acme-v02.api.letsencrypt.org/directory".to_owned(),
            acme_root: None,
            trial_ports: (27100, 27109),
            game_server: None,
            web_client: None,
        }
    }
}

impl TeamConfig {
    /// Lit le fichier ; réglages par défaut s'il n'existe pas.
    ///
    /// # Errors
    /// Fichier illisible, version inconnue ou adresse mal écrite.
    pub fn load(path: &Path) -> Result<Self, TeamError> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(TeamError::file(path, e)),
        };
        let config: Self = toml::from_str(&text).map_err(|e| TeamError::file(path, e))?;
        if config.version != 1 {
            return Err(TeamError::file(
                path,
                format!("version {} inconnue ; version lue ici : 1", config.version),
            ));
        }
        let a = &config.address;
        let ok = a.parse::<IpAddr>().is_ok()
            || a.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
        if !ok || a.len() > 253 {
            return Err(TeamError::file(
                path,
                format!(
                    "address = « {a} » : écrire une IP ou un nom de domaine, sans https:// ni port"
                ),
            ));
        }
        Ok(config)
    }

    /// Texte TOML.
    ///
    /// # Errors
    /// Ne se produit pas avec des valeurs lues par [`Self::load`].
    pub fn to_toml(&self) -> Result<String, TeamError> {
        toml::to_string_pretty(self).map_err(|e| TeamError::Invalid(e.to_string()))
    }

    /// Adresse du panneau, telle que l'équipe la tape.
    #[must_use]
    pub fn url(&self) -> String {
        let host = match self.address.parse::<IpAddr>() {
            Ok(IpAddr::V6(v6)) => format!("[{v6}]"),
            _ if self.address.is_empty() => "127.0.0.1".to_owned(),
            _ => self.address.clone(),
        };
        let port = if self.public_port == 0 {
            self.port
        } else {
            self.public_port
        };
        if port == 443 {
            format!("https://{host}")
        } else {
            format!("https://{host}:{port}")
        }
    }

    /// `true` si l'adresse peut recevoir un certificat public : joignable d'Internet, sur le
    /// port 443 que l'autorité vient vérifier.
    #[must_use]
    pub fn can_have_public_certificate(&self) -> bool {
        let port = if self.public_port == 0 {
            self.port
        } else {
            self.public_port
        };
        let public = match self.address.parse::<IpAddr>() {
            Ok(IpAddr::V4(v4)) => {
                let o = v4.octets();
                !(v4.is_private()
                    || v4.is_loopback()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_documentation()
                    || (o[0] == 100 && (64..128).contains(&o[1])))
            }
            Ok(IpAddr::V6(v6)) => v6.segments()[0] & 0xe000 == 0x2000,
            Err(_) => self.address.contains('.') && !self.address.ends_with(".local"),
        };
        self.tls == TlsMode::Auto
            && !self.behind_proxy
            && port == 443
            && (public || self.acme_root.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adresse_et_certificat_public() {
        let with = |address: &str, port| TeamConfig {
            address: address.into(),
            port,
            ..TeamConfig::default()
        };
        assert_eq!(with("51.15.1.2", 443).url(), "https://51.15.1.2");
        assert_eq!(
            with("2a01:4f8::1", 8443).url(),
            "https://[2a01:4f8::1]:8443"
        );
        assert!(with("51.15.1.2", 443).can_have_public_certificate());
        assert!(with("equipe.exemple.fr", 443).can_have_public_certificate());
        for no in [
            "192.168.1.20",
            "10.0.0.2",
            "100.64.3.1",
            "",
            "nas.local",
            "fe80::1",
        ] {
            assert!(!with(no, 443).can_have_public_certificate(), "{no}");
        }
        assert!(!with("51.15.1.2", 8443).can_have_public_certificate());
    }

    #[test]
    fn aller_retour() {
        let dir = std::env::temp_dir().join(format!("se_team_config_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(CONFIG_FILE);
        assert_eq!(TeamConfig::load(&path).unwrap(), TeamConfig::default());
        std::fs::write(&path, TeamConfig::default().to_toml().unwrap()).unwrap();
        assert_eq!(TeamConfig::load(&path).unwrap(), TeamConfig::default());
        std::fs::write(&path, "address = \"https://x.fr\"").unwrap();
        assert!(TeamConfig::load(&path).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
