//! Configuration du serveur MCP : port, clients autorisés (jeton + permissions).
//!
//! ```toml
//! version = 1
//! enabled = true
//! port = 7878
//!
//! [[clients]]
//! name = "claude-code"
//! token = "…"
//! permissions = ["read", "scenes", "scripts", "run"]
//! ```

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::Path;

use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq as _;

/// Port HTTP par défaut.
pub const DEFAULT_PORT: u16 = 7878;

/// Version du format de configuration.
const CONFIG_VERSION: u32 = 1;

/// Ce qu'un client a le droit de faire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Permission {
    /// Lire le monde, les logs, prendre des captures.
    Read,
    /// Modifier les entités et les scènes.
    Scenes,
    /// Écrire et recharger des scripts.
    Scripts,
    /// Lancer, mettre en pause, avancer la simulation.
    Run,
}

impl Permission {
    /// Toutes les permissions.
    pub const ALL: [Self; 4] = [Self::Read, Self::Scenes, Self::Scripts, Self::Run];

    /// Nom dans la configuration.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Scenes => "scenes",
            Self::Scripts => "scripts",
            Self::Run => "run",
        }
    }
}

/// Un client IA autorisé.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientEntry {
    /// Nom affiché dans le journal IA (ex. « claude-code »).
    pub name: String,
    /// Jeton secret à envoyer en `Authorization: Bearer <jeton>`.
    pub token: String,
    /// Permissions accordées.
    pub permissions: Vec<Permission>,
}

impl ClientEntry {
    /// `true` si le client a `permission`.
    #[must_use]
    pub fn can(&self, permission: Permission) -> bool {
        self.permissions.contains(&permission)
    }
}

/// Configuration du serveur MCP (fichier TOML versionné).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpConfig {
    /// Version du format.
    pub version: u32,
    /// Serveur actif.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Port HTTP (sur `127.0.0.1` uniquement).
    #[serde(default = "default_port")]
    pub port: u16,
    /// Clients autorisés.
    #[serde(default)]
    pub clients: Vec<ClientEntry>,
}

fn default_true() -> bool {
    true
}

fn default_port() -> u16 {
    DEFAULT_PORT
}

/// Erreurs de configuration.
#[derive(Debug, thiserror::Error)]
pub enum McpConfigError {
    /// Fichier illisible ou impossible à écrire.
    #[error("configuration MCP « {path} » : {message}")]
    Io {
        /// Chemin.
        path: String,
        /// Détail.
        message: String,
    },
    /// TOML invalide.
    #[error("configuration MCP « {path} » invalide : {message}")]
    Parse {
        /// Chemin.
        path: String,
        /// Détail donné par `toml`.
        message: String,
    },
}

/// Jeton aléatoire de 256 bits en hexadécimal.
///
/// Utilise les clés aléatoires que la bibliothèque standard tire du système
/// (`RandomState`), sans dépendance supplémentaire.
#[must_use]
pub fn generate_token() -> String {
    let mut out = String::with_capacity(64);
    for i in 0..4u64 {
        let mut h = RandomState::new().build_hasher();
        h.write_u64(i);
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

impl Default for McpConfig {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            enabled: true,
            port: DEFAULT_PORT,
            clients: Vec::new(),
        }
    }
}

impl McpConfig {
    /// Configuration avec un client `name` ayant toutes les permissions et un jeton neuf.
    #[must_use]
    pub fn with_client(name: &str) -> Self {
        Self {
            clients: vec![ClientEntry {
                name: name.to_owned(),
                token: generate_token(),
                permissions: Permission::ALL.to_vec(),
            }],
            ..Self::default()
        }
    }

    /// Client correspondant à `token`.
    #[must_use]
    pub fn client_by_token(&self, token: &str) -> Option<&ClientEntry> {
        // Temps constant : la durée de la réponse ne dit ni combien de caractères sont justes,
        // ni quel client correspond.
        let mut found = None;
        for client in &self.clients {
            let same = bool::from(client.token.as_bytes().ct_eq(token.as_bytes()));
            if same && !client.token.is_empty() && found.is_none() {
                found = Some(client);
            }
        }
        found
    }

    /// Lit la configuration, ou la crée (client « claude-code », toutes permissions, jeton
    /// aléatoire) si le fichier n'existe pas.
    ///
    /// # Errors
    /// [`McpConfigError`] si le fichier est illisible, invalide, ou ne peut être créé.
    pub fn load_or_create(path: &Path) -> Result<Self, McpConfigError> {
        Self::load_or_create_on(path, None)
    }

    /// Comme [`Self::load_or_create`], avec un port choisi au lancement (`--mcp-port`). Un
    /// fichier créé ici le porte, pour que l'IA qui le lit trouve le serveur ; un fichier
    /// existant n'est pas modifié, un autre programme peut s'en servir.
    ///
    /// # Errors
    /// [`McpConfigError`] si le fichier est illisible, invalide, ou ne peut être créé.
    pub fn load_or_create_on(path: &Path, port: Option<u16>) -> Result<Self, McpConfigError> {
        let io = |e: std::io::Error| McpConfigError::Io {
            path: path.display().to_string(),
            message: e.to_string(),
        };
        if !path.exists() {
            let mut config = Self::with_client("claude-code");
            config.port = port.unwrap_or(config.port);
            config.save(path)?;
            return Ok(config);
        }
        let text = std::fs::read_to_string(path).map_err(io)?;
        let mut config: Self = toml::from_str(&text).map_err(|e| McpConfigError::Parse {
            path: path.display().to_string(),
            message: e.to_string(),
        })?;
        config.port = port.unwrap_or(config.port);
        Ok(config)
    }

    /// Écrit la configuration en TOML.
    ///
    /// # Errors
    /// [`McpConfigError::Io`].
    pub fn save(&self, path: &Path) -> Result<(), McpConfigError> {
        let io = |message: String| McpConfigError::Io {
            path: path.display().to_string(),
            message,
        };
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| io(e.to_string()))?;
        }
        let text = toml::to_string_pretty(self).map_err(|e| io(e.to_string()))?;
        se_core::write_atomic(path, text).map_err(|e| io(e.to_string()))?;
        // Le fichier contient les jetons : lisible par son propriétaire seulement. Sous
        // Windows, le dossier de l'utilisateur est déjà fermé aux autres comptes.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
                .map_err(|e| io(e.to_string()))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_random_and_long() {
        let a = generate_token();
        assert_eq!(a.len(), 64);
        assert_ne!(a, generate_token());
    }

    #[test]
    fn a_new_file_names_the_port_in_use() {
        let dir = std::env::temp_dir().join(format!("se_mcp_port_{}", std::process::id()));
        let path = dir.join("mcp.toml");
        let made = McpConfig::load_or_create_on(&path, Some(7899)).unwrap();
        assert_eq!(made.port, 7899);
        assert_eq!(McpConfig::load_or_create(&path).unwrap(), made);
        // Le fichier d'un autre programme garde son port.
        assert_eq!(
            McpConfig::load_or_create_on(&path, Some(7900))
                .unwrap()
                .port,
            7900
        );
        assert_eq!(McpConfig::load_or_create(&path).unwrap().port, 7899);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn config_roundtrip_and_lookup() {
        let config = McpConfig::with_client("ia");
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(text.contains("permissions = [\n"), "{text}");
        let back: McpConfig = toml::from_str(&text).unwrap();
        assert_eq!(back, config);
        let token = &config.clients[0].token;
        assert_eq!(config.client_by_token(token).unwrap().name, "ia");
        assert!(config.client_by_token("faux").is_none());
        assert!(config.client_by_token("").is_none());
    }
}
