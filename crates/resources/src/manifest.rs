//! Manifeste de ressource `.seres` (TOML).
//!
//! ```toml
//! version = 1
//! name = "inventaire"
//! description = "Sac du joueur"
//! resource_version = "0.1.0"
//! dependencies = ["base"]
//! server_scripts = ["server/main.luau"]
//! client_scripts = ["client/hud.luau"]
//! shared_scripts = ["shared/config.luau"]
//! ```
//!
//! Les scripts listés sont des **scripts globaux** (`on_start()`, `on_tick(dt)`). Les autres
//! `.luau` des dossiers `server/`, `client/` et `shared/` sont des scripts d'entité
//! (composant `Script` avec `path = "inventaire/server/porte.luau"`).

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::ResourceError;
use crate::error::io;

/// Version actuelle du format `.seres`.
pub const RESOURCE_MANIFEST_VERSION: u32 = 1;

/// Extension des manifestes de ressource.
pub const RESOURCE_EXTENSION: &str = "seres";

/// Contenu d'un fichier `.seres`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceManifest {
    /// Version du format (actuellement [`RESOURCE_MANIFEST_VERSION`]).
    pub version: u32,
    /// Nom de la ressource ; doit être celui de son dossier.
    pub name: String,
    /// Description libre.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Auteur.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    /// Version de la ressource (libre, ex. « 1.2.0 »).
    #[serde(default = "default_resource_version")]
    pub resource_version: String,
    /// Ressources à démarrer avant celle-ci.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependencies: Vec<String>,
    /// Scripts globaux serveur (chemins relatifs à la ressource, sous `server/`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub server_scripts: Vec<String>,
    /// Scripts globaux client (sous `client/`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub client_scripts: Vec<String>,
    /// Scripts globaux partagés (sous `shared/`), chargés des deux côtés.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_scripts: Vec<String>,
}

fn default_resource_version() -> String {
    "0.1.0".to_owned()
}

/// Nom de ressource autorisé : lettres minuscules ASCII, chiffres, `_` et `-`, 1 à 64
/// caractères, commençant par une lettre.
#[must_use]
pub fn is_valid_resource_name(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 64
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

impl ResourceManifest {
    /// Manifeste minimal pour la ressource `name`.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            version: RESOURCE_MANIFEST_VERSION,
            name: name.into(),
            description: String::new(),
            author: String::new(),
            resource_version: default_resource_version(),
            dependencies: Vec::new(),
            server_scripts: Vec::new(),
            client_scripts: Vec::new(),
            shared_scripts: Vec::new(),
        }
    }

    /// Lit et valide un `.seres`. `path` sert aux messages d'erreur.
    ///
    /// # Errors
    /// [`ResourceError::Manifest`] (TOML invalide, version, nom, chemins de scripts).
    pub fn from_toml(text: &str, path: &str) -> Result<Self, ResourceError> {
        let err = |message: String| ResourceError::Manifest {
            path: path.to_owned(),
            message,
        };
        let manifest: Self = toml::from_str(text).map_err(|e| err(e.to_string()))?;
        if manifest.version != RESOURCE_MANIFEST_VERSION {
            return Err(err(format!(
                "version {} non prise en charge (attendue : {RESOURCE_MANIFEST_VERSION})",
                manifest.version
            )));
        }
        manifest.validate().map_err(err)?;
        Ok(manifest)
    }

    /// Lit le fichier `path`.
    ///
    /// # Errors
    /// [`ResourceError::Io`] ou [`ResourceError::Manifest`].
    pub fn load(path: &Path) -> Result<Self, ResourceError> {
        let text = std::fs::read_to_string(path).map_err(|e| io(path, &e))?;
        Self::from_toml(&text, &path.display().to_string())
    }

    /// Texte TOML du manifeste.
    #[must_use]
    pub fn to_toml(&self) -> String {
        toml::to_string(self).unwrap_or_default()
    }

    fn validate(&self) -> Result<(), String> {
        if !is_valid_resource_name(&self.name) {
            return Err(format!(
                "nom « {} » invalide : lettres minuscules, chiffres, « _ » ou « - », commençant par une lettre",
                self.name
            ));
        }
        for dep in &self.dependencies {
            if !is_valid_resource_name(dep) {
                return Err(format!("dépendance « {dep} » : nom invalide"));
            }
            if dep == &self.name {
                return Err("une ressource ne peut pas dépendre d'elle-même".to_owned());
            }
        }
        for (list, folder) in [
            (&self.server_scripts, "server"),
            (&self.client_scripts, "client"),
            (&self.shared_scripts, "shared"),
        ] {
            for script in list {
                check_script_path(script, folder)?;
            }
        }
        Ok(())
    }

    /// Scripts globaux d'un dossier (`server`, `client` ou `shared`).
    pub(crate) fn globals_of(&self, folder: &str) -> &[String] {
        match folder {
            "server" => &self.server_scripts,
            "client" => &self.client_scripts,
            _ => &self.shared_scripts,
        }
    }
}

/// Vérifie qu'un chemin de script est relatif, sans `..`, sous `folder/`, en `.luau`.
pub(crate) fn check_script_path(script: &str, folder: &str) -> Result<(), String> {
    let parts: Vec<&str> = script.split('/').collect();
    let safe = parts.len() >= 2
        && parts[0] == folder
        && parts
            .iter()
            .all(|p| !p.is_empty() && *p != "." && *p != ".." && !p.contains('\\'))
        && script.ends_with(".luau");
    if safe {
        Ok(())
    } else {
        Err(format!(
            "script « {script} » refusé : chemin relatif attendu sous « {folder}/ », extension .luau, sans « .. » (ex. « {folder}/main.luau »)"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_full_manifest() {
        let m = ResourceManifest::from_toml(
            r#"
version = 1
name = "inventaire"
description = "Sac"
dependencies = ["base"]
server_scripts = ["server/main.luau"]
client_scripts = ["client/hud.luau"]
shared_scripts = ["shared/config.luau"]
"#,
            "inventaire.seres",
        )
        .unwrap();
        assert_eq!(m.name, "inventaire");
        assert_eq!(m.resource_version, "0.1.0");
        let back = ResourceManifest::from_toml(&m.to_toml(), "x").unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn rejects_bad_paths_and_versions() {
        let bad_path = ResourceManifest::from_toml(
            "version = 1\nname = \"a\"\nserver_scripts = [\"client/x.luau\"]",
            "a.seres",
        )
        .unwrap_err()
        .to_string();
        assert!(bad_path.contains("sous « server/ »"), "{bad_path}");
        let escape = ResourceManifest::from_toml(
            "version = 1\nname = \"a\"\nserver_scripts = [\"server/../../x.luau\"]",
            "a.seres",
        );
        assert!(escape.is_err());
        let version = ResourceManifest::from_toml("version = 9\nname = \"a\"", "a.seres")
            .unwrap_err()
            .to_string();
        assert!(version.contains("version 9"), "{version}");
        let unknown = ResourceManifest::from_toml("version = 1\nname = \"a\"\nfoo = 1", "a.seres");
        assert!(unknown.is_err());
        assert!(!is_valid_resource_name("Inventaire"));
        assert!(!is_valid_resource_name("../x"));
        assert!(is_valid_resource_name("chat-2"));
    }
}
