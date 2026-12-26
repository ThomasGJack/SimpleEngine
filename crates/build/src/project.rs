//! Fichier projet `.seproj` (TOML) : nom du jeu, version, scène de départ, dossier d'assets,
//! filtrage 2D et réglages Steam.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::BuildError;
pub use crate::mods::ModsSettings;

/// Version actuelle du format `.seproj`.
pub const PROJECT_VERSION: u32 = 1;
/// Extension des fichiers projet.
pub const PROJECT_EXTENSION: &str = "seproj";

/// Contenu d'un fichier `.seproj`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectFile {
    /// Version du format (toujours [`PROJECT_VERSION`] pour l'instant).
    pub version: u32,
    /// Phase 157 : version du moteur avec laquelle le projet a été enregistré (« 0.2.0 »).
    /// Absente : projet d'avant la 0.2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    /// Nom affiché du jeu (titre de la fenêtre).
    pub name: String,
    /// Phase 108 : ce que contient le projet, en une phrase (liste des exemples).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Version du jeu (libre, ex. « 0.1.0 »).
    #[serde(default = "default_game_version")]
    pub game_version: String,
    /// Nom de l'exécutable distribué, sans extension (défaut : dérivé de `name`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executable: Option<String>,
    /// Dossier des assets, relatif au `.seproj`.
    #[serde(default = "default_assets")]
    pub assets: String,
    /// Scène chargée au lancement, relative au dossier des assets.
    pub start_scene: String,
    /// Filtrage 2D par défaut : `nearest` ou `linear`.
    #[serde(default = "default_filter")]
    pub filter: String,
    /// Phase 84 : jeu VR. Il démarre dans le casque OpenXR du joueur, et à l'écran si aucun
    /// casque ne répond.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub vr: bool,
    /// Réglages Steam (absents : jeu sans Steam).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steam: Option<SteamSettings>,
    /// Pipeline d'assets appliqué au build (phase 60), section `[pipeline]`.
    #[serde(default, skip_serializing_if = "PipelineSettings::is_default")]
    pub pipeline: PipelineSettings,
    /// Phase 69 : ressources démarrées par le jeu (dossiers de `assets/resources/`) ; les
    /// ressources officielles absentes du projet sont ajoutées au build.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resources: Vec<String>,
    /// Phase 86 (Greffe) : ce que le créateur ouvre aux mods, section `[mods]`. Désactivé
    /// par défaut.
    #[serde(default, skip_serializing_if = "ModsSettings::is_default")]
    pub mods: ModsSettings,
    /// Phase 108 : jeu en ligne, section `[multiplayer]` (absente : jeu solo).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiplayer: Option<MultiplayerSettings>,
    /// Phase 164 : serveur du créateur (plantages, statistiques, sauvegardes en ligne), section
    /// `[creator]`. Absente : rien n'est demandé au joueur ni envoyé.
    #[serde(default, skip_serializing_if = "se_creator::CreatorConfig::is_empty")]
    pub creator: se_creator::CreatorConfig,
    /// Phase 147 : jeu sur téléphone, section `[mobile]`.
    #[serde(default, skip_serializing_if = "MobileSettings::is_default")]
    pub mobile: MobileSettings,
}

/// Section `[mobile]` d'un `.seproj` (phase 147). Tout est facultatif.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct MobileSettings {
    /// Identifiant unique de l'application (« com.monstudio.monjeu »). À choisir avant de
    /// publier : il ne pourra plus changer. Absent : dérivé du nom de l'exécutable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub application_id: Option<String>,
    /// Sens de l'écran.
    pub orientation: MobileOrientation,
    /// Icône PNG, relative au dossier des assets (absente : celle du moteur).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Numéro de version pour la boutique, plus grand à chaque publication (absent : calculé
    /// depuis `game_version`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_code: Option<u32>,
    /// Compteur d'images par seconde par-dessus le jeu, pour un essai (à retirer avant de
    /// publier).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub show_fps: bool,
}

impl MobileSettings {
    /// `true` si tous les réglages ont leur valeur par défaut (section omise à l'écriture).
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Sens de l'écran d'un jeu sur téléphone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MobileOrientation {
    /// Couché (les deux sens).
    #[default]
    Landscape,
    /// Debout.
    Portrait,
    /// Celui que tient le joueur.
    Auto,
}

/// Plus grand numéro de version accepté par Google Play.
const MAX_VERSION_CODE: u32 = 2_100_000_000;

/// `true` pour un identifiant d'application valide : au moins deux mots séparés par des points,
/// chacun commençant par une lettre.
fn is_application_id(id: &str) -> bool {
    id.split('.').count() >= 2
        && id.split('.').all(|word| {
            word.starts_with(|c: char| c.is_ascii_alphabetic())
                && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

/// Section `[multiplayer]` d'un `.seproj` : le serveur lancé par « Jouer à plusieurs » et
/// rejoint par le jeu compilé (phase 108).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MultiplayerSettings {
    /// Configuration `.seserver`, relative au dossier des assets.
    pub server: String,
    /// Adresse que rejoint le jeu compilé (`IP:PORT` ou `nom.de.domaine:port`).
    #[serde(default = "default_address")]
    pub address: String,
    /// Phase 171 : le jeu s'ouvre sur sa scène en solo et ne rejoint le serveur que par un
    /// bouton d'écran `online`. Absent ou faux : il le rejoint au lancement.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub menu: bool,
    /// Phase 215 : le jeu compilé s'ouvre sur « Jouer entre amis » (inviter, ou entrer avec un
    /// code). Un jeu qui a son propre menu (`menu`) y met un bouton d'action `invite`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub friends: bool,
    /// Phase 215 : relais des parties entre amis, `serelais://nom:port/CLÉ` (absent : celui du
    /// moteur ; dans la même maison, il n'en faut pas).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay: Option<String>,
    /// Phase 215 : page web où le jeu se joue ; les liens d'invitation y mènent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    /// Noms des autres joueurs au-dessus d'eux, en 3D (défaut : oui). Le joueur peut les cacher
    /// (`options.game.names`).
    #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
    pub names: bool,
}

impl MultiplayerSettings {
    /// Le jeu s'ouvre sans rejoindre le serveur : sur son menu, ou sur « Jouer entre amis ».
    #[must_use]
    pub fn opens_alone(&self) -> bool {
        self.menu || self.friends
    }
}

fn yes() -> bool {
    true
}

fn default_address() -> String {
    "127.0.0.1:5000".to_owned()
}

/// Section `[pipeline]` d'un `.seproj` (phase 60). Tout est activé par défaut.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PipelineSettings {
    /// Assets toujours inclus en plus de ceux atteints depuis la scène de départ (chemins
    /// relatifs aux assets ; motifs `dossier/*.png` et dossiers acceptés). Ex. scènes
    /// chargées par un script avec un nom calculé.
    pub keep: Vec<String>,
    /// Exclut les assets jamais référencés.
    pub strip_unused: bool,
    /// Regroupe les petites images de sprites dans un atlas.
    pub atlas: bool,
    /// Compression des textures : `auto` (tout sauf le pixel art), `compressed` (ou `bc7`,
    /// son nom d'avant la phase 134) ou `png`. Le format vient de la machine visée.
    pub textures: String,
    /// Format des textures du paquet mobile : `astc` (appareils récents) ou `etc2` (tout
    /// Android).
    pub mobile_textures: String,
    /// Compacte les JSON de données (scènes, prefabs, animations).
    pub minify_json: bool,
}

/// Valeurs de [`PipelineSettings::mobile_textures`].
pub const MOBILE_TEXTURES: [&str; 2] = ["astc", "etc2"];

impl Default for PipelineSettings {
    fn default() -> Self {
        Self {
            keep: Vec::new(),
            strip_unused: true,
            atlas: true,
            textures: "auto".to_owned(),
            mobile_textures: "astc".to_owned(),
            minify_json: true,
        }
    }
}

impl PipelineSettings {
    /// `true` si tous les réglages ont leur valeur par défaut (section omise à l'écriture).
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Section `[steam]` d'un `.seproj`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SteamSettings {
    /// App ID Steamworks (480 = Spacewar, l'application de test de Valve).
    pub app_id: u32,
    /// ID du dépôt Windows (par convention App ID + 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depot_id: Option<u32>,
    /// Phase 61 : ID du dépôt Linux et Steam Deck (par défaut App ID + 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linux_depot_id: Option<u32>,
    /// Phase 61 : ID du dépôt macOS (par défaut App ID + 3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub macos_depot_id: Option<u32>,
    /// Relance le jeu via Steam s'il est ouvert hors de Steam (recommandé pour la version
    /// publiée, désactivé par défaut pour les tests).
    #[serde(default)]
    pub require_steam: bool,
}

impl SteamSettings {
    /// ID du dépôt Windows : celui du fichier, sinon App ID + 1.
    #[must_use]
    pub fn depot(&self) -> u32 {
        self.depot_id.unwrap_or(self.app_id.saturating_add(1))
    }

    /// ID du dépôt Linux (et Steam Deck) : celui du fichier, sinon App ID + 2.
    #[must_use]
    pub fn linux_depot(&self) -> u32 {
        self.linux_depot_id.unwrap_or(self.app_id.saturating_add(2))
    }

    /// ID du dépôt macOS : celui du fichier, sinon App ID + 3.
    #[must_use]
    pub fn macos_depot(&self) -> u32 {
        self.macos_depot_id.unwrap_or(self.app_id.saturating_add(3))
    }
}

fn default_game_version() -> String {
    "0.1.0".to_owned()
}

fn default_assets() -> String {
    "assets".to_owned()
}

fn default_filter() -> String {
    "nearest".to_owned()
}

impl ProjectFile {
    /// Lit et valide un `.seproj` depuis du texte. `origin` sert aux messages d'erreur.
    ///
    /// # Errors
    /// TOML invalide, version inconnue ou champ invalide.
    pub fn from_toml(text: &str, origin: &str) -> Result<Self, BuildError> {
        // Un projet d'une version plus récente peut contenir des clés inconnues ici : dire
        // laquelle installer vaut mieux que « unknown field ».
        let newer = || {
            let table: toml::Table = toml::from_str(text).ok()?;
            let engine = table.get("engine")?.as_str()?;
            match se_compat::relation(Some(engine), se_compat::engine_version()) {
                se_compat::Relation::Newer(v) => Some(format!(
                    " ; ce projet vient de SimpleEngine {v}, ce moteur est en {} : installer la version {v} (elles s'installent côte à côte)",
                    se_compat::ENGINE_VERSION
                )),
                _ => None,
            }
        };
        let project = toml::from_str::<Self>(text)
            .map_err(|e| BuildError::Project {
                path: origin.to_owned(),
                reason: e.to_string(),
            })
            .and_then(|p| p.validate(origin).map(|()| p));
        project.map_err(|e| match (e, newer()) {
            (BuildError::Project { path, reason }, Some(hint)) => BuildError::Project {
                path,
                reason: reason.trim_end().to_owned() + &hint,
            },
            (e, _) => e,
        })
    }

    /// Lit et valide le fichier `path`.
    ///
    /// # Errors
    /// Fichier illisible ou invalide.
    pub fn load(path: &Path) -> Result<Self, BuildError> {
        let text =
            se_core::read_text(path, "un fichier .seproj").map_err(|e| BuildError::io(path, &e))?;
        Self::from_toml(&text, &path.display().to_string())
    }

    /// Texte TOML du projet.
    ///
    /// # Errors
    /// Ne devrait pas arriver (structure toujours sérialisable).
    pub fn to_toml(&self) -> Result<String, BuildError> {
        toml::to_string_pretty(self).map_err(|e| BuildError::Project {
            path: self.name.clone(),
            reason: e.to_string(),
        })
    }

    fn validate(&self, origin: &str) -> Result<(), BuildError> {
        let fail = |reason: String| {
            Err(BuildError::Project {
                path: origin.to_owned(),
                reason,
            })
        };
        if self.version != PROJECT_VERSION {
            return fail(format!(
                "version {} inconnue ; versions prises en charge : {PROJECT_VERSION}",
                self.version
            ));
        }
        if let Some(Err(reason)) = self.engine.as_deref().map(str::parse::<se_compat::Version>) {
            return fail(format!("engine : {reason}"));
        }
        if self.name.trim().is_empty() {
            return fail("« name » est vide".to_owned());
        }
        if !matches!(self.filter.as_str(), "nearest" | "linear") {
            return fail(format!(
                "filter = « {} » ; valeurs possibles : nearest, linear",
                self.filter
            ));
        }
        if !is_safe_relative(&self.start_scene) {
            return fail(format!(
                "start_scene = « {} » doit être un chemin relatif au dossier des assets, sans « .. »",
                self.start_scene
            ));
        }
        if let Some(exe) = &self.executable
            && sanitize_file_name(exe) != *exe
        {
            return fail(format!(
                "executable = « {exe} » contient des caractères interdits ; proposition : « {} »",
                sanitize_file_name(exe)
            ));
        }
        if se_assetpipe::TextureMode::parse(&self.pipeline.textures).is_err() {
            return fail(format!(
                "pipeline.textures = « {} » ; valeurs possibles : auto, compressed, png",
                self.pipeline.textures
            ));
        }
        if let Err(e) = self.creator.check() {
            return fail(format!("[creator] : {e}"));
        }
        if !MOBILE_TEXTURES.contains(&self.pipeline.mobile_textures.as_str()) {
            return fail(format!(
                "pipeline.mobile_textures = « {} » ; valeurs possibles : {}",
                self.pipeline.mobile_textures,
                MOBILE_TEXTURES.join(", ")
            ));
        }
        if let Some(bad) = self
            .resources
            .iter()
            .find(|r| r.is_empty() || r.contains(['/', '\\']) || r.contains(".."))
        {
            return fail(format!(
                "resources : « {bad} » doit être un nom de ressource (dossier de assets/resources)"
            ));
        }
        if let Some(bad) = self.pipeline.keep.iter().find(|k| !is_safe_relative(k)) {
            return fail(format!(
                "pipeline.keep : « {bad} » doit être relatif au dossier des assets, sans « .. »"
            ));
        }
        if let Err(reason) = self.mods.validate() {
            return fail(reason);
        }
        if let Some(multiplayer) = &self.multiplayer {
            if !is_safe_relative(&multiplayer.server) {
                return fail(format!(
                    "multiplayer.server = « {} » doit être un fichier .seserver relatif au \
                     dossier des assets, sans « .. »",
                    multiplayer.server
                ));
            }
            if !multiplayer
                .address
                .rsplit_once(':')
                .is_some_and(|(host, port)| !host.is_empty() && port.parse::<u16>().is_ok())
            {
                return fail(format!(
                    "multiplayer.address = « {} » ; attendu : adresse:port, ex. 127.0.0.1:5000",
                    multiplayer.address
                ));
            }
        }
        if let Some(id) = &self.mobile.application_id
            && !is_application_id(id)
        {
            return fail(format!(
                "mobile.application_id = « {id} » ; attendu : des mots séparés par des points, \
                 sans espace ni accent, ex. com.monstudio.monjeu"
            ));
        }
        if let Some(icon) = &self.mobile.icon
            && !is_safe_relative(icon)
        {
            return fail(format!(
                "mobile.icon = « {icon} » doit être relatif au dossier des assets, sans « .. »"
            ));
        }
        if let Some(code) = self.mobile.version_code
            && !(1..=MAX_VERSION_CODE).contains(&code)
        {
            return fail(format!(
                "mobile.version_code = {code} ; valeurs possibles : 1 à {MAX_VERSION_CODE}"
            ));
        }
        if self.steam.is_some_and(|s| s.app_id == 0) {
            return fail(
                "steam.app_id ne peut pas valoir 0 (480 = application de test)".to_owned(),
            );
        }
        Ok(())
    }

    /// Nom de l'exécutable distribué (sans extension).
    #[must_use]
    pub fn executable_name(&self) -> String {
        self.executable
            .clone()
            .unwrap_or_else(|| sanitize_file_name(&self.name))
    }

    /// Identifiant de l'application sur téléphone (`[mobile] application_id`, sinon dérivé du
    /// nom de l'exécutable).
    #[must_use]
    pub fn application_id(&self) -> String {
        if let Some(id) = &self.mobile.application_id {
            return id.clone();
        }
        let word: String = self
            .executable_name()
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_lowercase();
        // Un mot commence par une lettre (« 2048 », nom sans lettre latine).
        if word.starts_with(|c: char| c.is_ascii_alphabetic()) {
            format!("fr.simplegames.{word}")
        } else {
            format!("fr.simplegames.jeu{word}")
        }
    }

    /// Numéro de version sur téléphone : `[mobile] version_code`, sinon 1.2.3 → 1 002 003.
    #[must_use]
    pub fn version_code(&self) -> u32 {
        self.mobile.version_code.unwrap_or_else(|| {
            let mut parts = self.game_version.split(['.', '-', '+']).map(|p| {
                p.chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
                    .parse::<u32>()
                    .unwrap_or(0)
            });
            let mut next = |max: u32| parts.next().unwrap_or(0).min(max);
            (next(2_000) * 1_000_000 + next(999) * 1_000 + next(999)).max(1)
        })
    }

    /// Identifiant du jeu pour les mods (`[mods] game_id`, sinon dérivé du nom).
    #[must_use]
    pub fn game_id(&self) -> String {
        self.mods.game_id.clone().unwrap_or_else(|| {
            sanitize_file_name(&self.name)
                .to_lowercase()
                .replace([' ', '_'], "-")
        })
    }

    /// Dossier des assets, pour un `.seproj` situé dans `project_dir`.
    #[must_use]
    pub fn assets_dir(&self, project_dir: &Path) -> PathBuf {
        project_dir.join(&self.assets)
    }
}

/// `true` si `path` est relatif, non vide et ne remonte pas (`..`).
#[must_use]
pub fn is_safe_relative(path: &str) -> bool {
    let p = Path::new(path);
    !path.is_empty()
        && p.components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// Nom de fichier sûr sur Windows : lettres, chiffres, `-`, `_` ; le reste devient `_`.
#[must_use]
pub fn sanitize_file_name(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "game".to_owned()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str = "version = 1\nname = \"Mon jeu\"\nstart_scene = \"scenes/a.sescene\"\n";

    #[test]
    fn defaults_are_filled() {
        let p = ProjectFile::from_toml(MINIMAL, "test").unwrap();
        assert_eq!(p.assets, "assets");
        assert_eq!(p.filter, "nearest");
        assert_eq!(p.executable_name(), "Mon_jeu");
        assert!(p.steam.is_none());
        assert!(!p.vr);
    }

    #[test]
    fn vr_is_kept_when_the_project_is_saved() {
        let text = format!("{MINIMAL}vr = true\n[steam]\napp_id = 480\n");
        let p = ProjectFile::from_toml(&text, "test").unwrap();
        assert!(p.vr);
        let again = ProjectFile::from_toml(&p.to_toml().unwrap(), "test").unwrap();
        assert_eq!(again, p);
    }

    #[test]
    fn multiplayer_section_is_checked() {
        let read = |section: &str| {
            ProjectFile::from_toml(&format!("{MINIMAL}[multiplayer]\n{section}"), "test")
        };
        let ok = read("server = \"serveur.seserver\"\n").unwrap();
        assert_eq!(ok.multiplayer.unwrap().address, "127.0.0.1:5000");
        let err = read("server = \"../x.seserver\"\n").unwrap_err();
        assert!(err.to_string().contains("multiplayer.server"), "{err}");
        let err = read("server = \"a.seserver\"\naddress = \"localhost\"\n").unwrap_err();
        assert!(err.to_string().contains("adresse:port"), "{err}");
    }

    #[test]
    fn steam_depot_defaults_to_app_plus_one() {
        let text = format!("{MINIMAL}[steam]\napp_id = 480\n");
        let p = ProjectFile::from_toml(&text, "test").unwrap();
        assert_eq!(p.steam.unwrap().depot(), 481);
    }

    #[test]
    fn errors_say_what_is_allowed() {
        let bad = MINIMAL.replace("version = 1", "version = 9");
        let err = ProjectFile::from_toml(&bad, "x.seproj")
            .unwrap_err()
            .to_string();
        assert!(err.contains("versions prises en charge : 1"), "{err}");

        let bad = format!("{MINIMAL}filter = \"cubic\"\n");
        let err = ProjectFile::from_toml(&bad, "x.seproj")
            .unwrap_err()
            .to_string();
        assert!(err.contains("nearest, linear"), "{err}");

        let bad = MINIMAL.replace("scenes/a.sescene", "../secret.sescene");
        assert!(ProjectFile::from_toml(&bad, "x").is_err());
    }

    #[test]
    fn a_project_from_a_newer_engine_says_which_version_to_install() {
        let text = format!("{MINIMAL}engine = \"99.1.0\"\n");
        assert!(ProjectFile::from_toml(&text, "x").is_ok());
        let text = format!("{text}nouveau = true\n");
        let err = ProjectFile::from_toml(&text, "x").unwrap_err().to_string();
        assert!(err.contains("installer la version 99.1.0"), "{err}");
        let bad = format!("{MINIMAL}engine = \"demain\"\n");
        assert!(ProjectFile::from_toml(&bad, "x").is_err());
    }

    #[test]
    fn round_trip() {
        let text = format!("{MINIMAL}[steam]\napp_id = 480\n");
        let p = ProjectFile::from_toml(&text, "t").unwrap();
        let again = ProjectFile::from_toml(&p.to_toml().unwrap(), "t").unwrap();
        assert_eq!(p, again);
    }
}
