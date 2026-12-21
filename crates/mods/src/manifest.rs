//! Manifeste `mod.toml` d'un mod `.semod`.
//!
//! ```toml
//! version = 1
//! id = "thomas.voitures-rapides"
//! name = "Voitures rapides"
//! authors = ["Thomas"]
//! mod_version = "1.2.0"
//! license = "CC-BY-4.0"
//! tags = ["vehicules"]
//!
//! [compat]
//! game = "ma-ville-rp"
//! game_version = ">=0.4, <0.6"
//! engine = ">=0.1"
//!
//! [dependencies]
//! "lib.ui-commune" = "^2.0"
//!
//! [permissions]
//! requests = ["ui", "audio"]
//!
//! [side]
//! kind = "both"
//!
//! [signature]
//! key = "ed25519:…"
//! files_hash = "sha256:…"
//! value = "…"
//! ```

use std::collections::BTreeMap;
use std::path::Path;

use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};

use crate::ModError;

/// Version du format `mod.toml`.
pub const MOD_FORMAT_VERSION: u32 = 1;
/// Nom du manifeste à la racine d'un mod.
pub const MOD_MANIFEST: &str = "mod.toml";
/// Extension des archives de mods.
pub const MOD_EXTENSION: &str = "semod";
/// Permissions qu'un mod peut demander (une par partie de l'API).
pub const KNOWN_PERMISSIONS: &[&str] = &[
    "entities",
    "ui",
    "audio",
    "input",
    "render",
    "net_events",
    "db",
    "hooks",
    "exports",
];

/// Côté où le mod tourne.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModSide {
    /// Client seulement (affichage, UI, son, entrées).
    Client,
    /// Serveur seulement (invisible pour le joueur).
    Server,
    /// Les deux.
    #[default]
    Both,
}

/// Section `[compat]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModCompat {
    /// Identifiant du jeu visé (`game_id` de son kit de mod).
    pub game: String,
    /// Versions du jeu acceptées (plage semver, défaut : toutes).
    #[serde(default = "any_version")]
    pub game_version: String,
    /// Versions du moteur acceptées (défaut : toutes).
    #[serde(default = "any_version")]
    pub engine: String,
    /// Phase 87 : versions de l'API Luau des mods acceptées (défaut : toutes).
    #[serde(default = "any_version")]
    pub api: String,
}

fn any_version() -> String {
    "*".to_owned()
}

/// Section `[permissions]`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModPermissions {
    /// Parties de l'API demandées (affichées avant installation).
    #[serde(default)]
    pub requests: Vec<String>,
}

/// Section `[side]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModSideSection {
    /// `client`, `server` ou `both`.
    #[serde(default)]
    pub kind: ModSide,
}

/// Phase 90 : section `[native]` d'un mod natif.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ModNative {
    /// Plateforme (`<os>-<arch>`, voir [`native_platform`]) → bibliothèque relative au mod.
    #[serde(default)]
    pub libraries: BTreeMap<String, String>,
}

/// Plateforme courante pour `[native] libraries` : `<os>-<arch>` (`linux-x86_64`…).
#[must_use]
pub fn native_platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// Section `[signature]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModSignature {
    /// Clé publique de l'auteur (`ed25519:<base64>`).
    pub key: String,
    /// Empreinte des fichiers du mod (`sha256:<hex>`).
    pub files_hash: String,
    /// Signature (base64) de `id`, `mod_version` et `files_hash`.
    pub value: String,
}

/// Contenu de `mod.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModManifest {
    /// Version du format.
    pub version: u32,
    /// Identifiant unique `auteur.nom` (minuscules, chiffres, tirets).
    pub id: String,
    /// Nom affiché.
    pub name: String,
    /// Auteurs.
    #[serde(default)]
    pub authors: Vec<String>,
    /// Version du mod (semver).
    pub mod_version: String,
    /// Licence choisie par le moddeur (CC-BY-4.0 proposée).
    #[serde(default = "default_license")]
    pub license: String,
    /// Mots-clés.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Description courte.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Jeu et moteur visés.
    pub compat: ModCompat,
    /// Dépendances : id → plage semver.
    #[serde(default)]
    pub dependencies: BTreeMap<String, String>,
    /// Permissions demandées.
    #[serde(default)]
    pub permissions: ModPermissions,
    /// Côté client, serveur ou les deux.
    #[serde(default)]
    pub side: ModSideSection,
    /// Phase 87 : conversion totale (remplace le jeu entier) ; refusée si le créateur du jeu
    /// ne l'autorise pas.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub total_conversion: bool,
    /// Phase 90 : bibliothèque native (DLL) du mod ; installée à la main seulement, jamais
    /// téléchargée par un serveur, chargée après confirmation du joueur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native: Option<ModNative>,
    /// Signature de l'auteur (absente : mod non signé, accepté en solo seulement).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<ModSignature>,
}

fn default_license() -> String {
    "CC-BY-4.0".to_owned()
}

/// `true` si `id` a la forme `auteur.nom` (minuscules, chiffres, tirets).
#[must_use]
pub fn is_valid_id(id: &str) -> bool {
    let mut parts = id.split('.');
    let ok = |p: &str| {
        !p.is_empty()
            && p.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    };
    matches!((parts.next(), parts.next(), parts.next()), (Some(a), Some(b), None) if ok(a) && ok(b))
}

impl ModManifest {
    /// Nouveau manifeste minimal (utilisé par `mod_create`).
    #[must_use]
    pub fn new(id: &str, name: &str, game: &str) -> Self {
        Self {
            version: MOD_FORMAT_VERSION,
            id: id.to_owned(),
            name: name.to_owned(),
            authors: Vec::new(),
            mod_version: "0.1.0".to_owned(),
            license: default_license(),
            tags: Vec::new(),
            description: String::new(),
            compat: ModCompat {
                game: game.to_owned(),
                game_version: any_version(),
                engine: any_version(),
                api: any_version(),
            },
            dependencies: BTreeMap::new(),
            permissions: ModPermissions::default(),
            side: ModSideSection::default(),
            total_conversion: false,
            native: None,
            signature: None,
        }
    }

    /// Lit et valide un manifeste depuis du texte.
    ///
    /// # Errors
    /// TOML invalide ou champ invalide (le message nomme le champ et les valeurs possibles).
    pub fn from_toml(text: &str, origin: &str) -> Result<Self, ModError> {
        let manifest: Self = toml::from_str(text).map_err(|e| ModError::Manifest {
            id: origin.to_owned(),
            path: origin.to_owned(),
            reason: e.to_string(),
        })?;
        manifest.validate(origin)?;
        Ok(manifest)
    }

    /// Lit `dir/mod.toml`.
    ///
    /// # Errors
    /// Fichier absent ou invalide.
    pub fn load(dir: &Path) -> Result<Self, ModError> {
        let path = dir.join(MOD_MANIFEST);
        let text = std::fs::read_to_string(&path).map_err(|e| ModError::Manifest {
            id: dir.display().to_string(),
            path: path.display().to_string(),
            reason: format!("manifeste illisible ({e}) : un mod doit contenir {MOD_MANIFEST}"),
        })?;
        Self::from_toml(&text, &path.display().to_string())
    }

    /// Texte TOML.
    #[must_use]
    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).unwrap_or_default()
    }

    /// Phase 90 : `true` si le mod contient du code natif.
    #[must_use]
    pub fn is_native(&self) -> bool {
        self.native.is_some()
    }

    /// Phase 90 : bibliothèque native pour la plateforme courante (`linux-x86_64`,
    /// `windows-x86_64`, `macos-aarch64`…), chemin relatif au mod.
    #[must_use]
    pub fn native_library(&self) -> Option<&str> {
        self.native
            .as_ref()?
            .libraries
            .get(&native_platform())
            .map(String::as_str)
    }

    /// Version du mod.
    ///
    /// # Errors
    /// Pas du semver (déjà vérifié par `validate`).
    pub fn semver(&self) -> Result<Version, ModError> {
        Version::parse(&self.mod_version).map_err(|e| {
            self.err(
                "mod.toml",
                &format!("mod_version = « {} » : {e}", self.mod_version),
            )
        })
    }

    fn err(&self, path: &str, reason: &str) -> ModError {
        ModError::Manifest {
            id: self.id.clone(),
            path: path.to_owned(),
            reason: reason.to_owned(),
        }
    }

    fn validate(&self, origin: &str) -> Result<(), ModError> {
        if self.version != MOD_FORMAT_VERSION {
            return Err(self.err(
                origin,
                &format!(
                    "version {} inconnue ; versions prises en charge : {MOD_FORMAT_VERSION}",
                    self.version
                ),
            ));
        }
        if !is_valid_id(&self.id) {
            return Err(self.err(
                origin,
                &format!(
                    "id = « {} » : forme attendue « auteur.nom » (minuscules, chiffres, tirets), ex. « thomas.voitures-rapides »",
                    self.id
                ),
            ));
        }
        if self.name.trim().is_empty() {
            return Err(self.err(origin, "« name » est vide"));
        }
        if let Err(e) = Version::parse(&self.mod_version) {
            return Err(self.err(
                origin,
                &format!(
                    "mod_version = « {} » n'est pas du semver ({e}), ex. « 1.2.0 »",
                    self.mod_version
                ),
            ));
        }
        for (field, req) in [
            ("compat.game_version", &self.compat.game_version),
            ("compat.engine", &self.compat.engine),
            ("compat.api", &self.compat.api),
        ] {
            if let Err(e) = VersionReq::parse(req) {
                return Err(self.err(
                    origin,
                    &format!(
                        "{field} = « {req} » : plage semver invalide ({e}), ex. « >=0.4, <0.6 »"
                    ),
                ));
            }
        }
        for (dep, req) in &self.dependencies {
            if !is_valid_id(dep) {
                return Err(self.err(
                    origin,
                    &format!("dépendance « {dep} » : id « auteur.nom » attendu"),
                ));
            }
            if dep == &self.id {
                return Err(self.err(origin, "un mod ne peut pas dépendre de lui-même"));
            }
            if let Err(e) = VersionReq::parse(req) {
                return Err(self.err(
                    origin,
                    &format!("dépendance « {dep} » = « {req} » : plage semver invalide ({e})"),
                ));
            }
        }
        if let Some(bad) = self
            .permissions
            .requests
            .iter()
            .find(|p| !KNOWN_PERMISSIONS.contains(&p.as_str()))
        {
            return Err(self.err(
                origin,
                &format!(
                    "permission « {bad} » inconnue ; permissions : {}",
                    KNOWN_PERMISSIONS.join(", ")
                ),
            ));
        }
        Ok(())
    }

    /// Vérifie la compatibilité avec le jeu et le moteur.
    ///
    /// # Errors
    /// Autre jeu, version du jeu ou du moteur hors plage.
    pub fn check_compat(
        &self,
        game_id: &str,
        game_version: &str,
        engine: &str,
    ) -> Result<(), ModError> {
        let refuse = |reason: String| {
            Err(ModError::Refused {
                id: self.id.clone(),
                reason,
            })
        };
        if self.compat.game != game_id {
            return refuse(format!(
                "fait pour le jeu « {} », pas pour « {game_id} »",
                self.compat.game
            ));
        }
        for (what, req, have) in [
            ("du jeu", &self.compat.game_version, game_version),
            ("du moteur", &self.compat.engine, engine),
            (
                "de l'API des mods",
                &self.compat.api,
                crate::runtime::MOD_API_VERSION,
            ),
        ] {
            let Ok(req_parsed) = VersionReq::parse(req) else {
                continue;
            };
            match lenient_version(have) {
                Some(v) if !req_parsed.matches(&v) => {
                    return refuse(format!(
                        "demande la version {what} « {req} », installée : {have}"
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// Lit une version tolérante (`0.4` → `0.4.0`).
#[must_use]
pub fn lenient_version(text: &str) -> Option<Version> {
    let text = text.trim().trim_start_matches('v');
    Version::parse(text).ok().or_else(|| {
        let parts: Vec<&str> = text.split('.').collect();
        let padded = match parts.len() {
            1 => format!("{text}.0.0"),
            2 => format!("{text}.0"),
            _ => return None,
        };
        Version::parse(&padded).ok()
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const SAMPLE: &str = r#"
version = 1
id = "thomas.voitures-rapides"
name = "Voitures rapides"
mod_version = "1.2.0"
[compat]
game = "demo"
game_version = ">=0.1, <0.6"
[dependencies]
"lib.ui-commune" = "^2.0"
[permissions]
requests = ["ui"]
"#;

    #[test]
    fn parse_and_compat() {
        let m = ModManifest::from_toml(SAMPLE, "test").unwrap();
        assert_eq!(m.license, "CC-BY-4.0");
        assert_eq!(m.side.kind, ModSide::Both);
        m.check_compat("demo", "0.1.0", "0.1.0").unwrap();
        let e = m
            .check_compat("demo", "0.7", "0.1.0")
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("thomas.voitures-rapides") && e.contains("0.7"),
            "{e}"
        );
        assert!(m.check_compat("autre", "0.1.0", "0.1.0").is_err());
        let back = ModManifest::from_toml(&m.to_toml(), "rt").unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn errors_name_the_field() {
        let bad = SAMPLE.replace("thomas.voitures-rapides", "Voitures");
        let e = ModManifest::from_toml(&bad, "t").unwrap_err().to_string();
        assert!(e.contains("auteur.nom"), "{e}");
        let bad = SAMPLE.replace("[\"ui\"]", "[\"fichiers\"]");
        let e = ModManifest::from_toml(&bad, "t").unwrap_err().to_string();
        assert!(e.contains("fichiers") && e.contains("audio"), "{e}");
        let bad = SAMPLE.replace("1.2.0", "un");
        assert!(
            ModManifest::from_toml(&bad, "t")
                .unwrap_err()
                .to_string()
                .contains("semver")
        );
    }
}
