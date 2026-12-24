//! État d'une installation : `install.json` à la racine du dossier d'installation.
//!
//! ```text
//! <racine>/
//!   install.json                 état (ce module)
//!   SimpleEngine Setup.exe       le hub (installeur sans charge utile)
//!   versions/0.1.0/...           une version installée (côte à côte possible)
//!   versions/0.1.0/.se-install/payload.json   manifeste, pour réparer
//! ```

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Result, SetupError};
use crate::version::Version;

/// Version actuelle du format `install.json`.
pub const STATE_VERSION: u32 = 1;
/// Nom du fichier d'état.
pub const STATE_FILE: &str = "install.json";
/// Dossier des versions.
pub const VERSIONS_DIR: &str = "versions";
/// Dossier interne d'une version (manifeste copié pour la réparation).
pub const META_DIR: &str = ".se-install";

/// Canal de mises à jour du hub.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    #[default]
    Stable,
    /// Les releases marquées « pre-release » sur GitHub.
    Preview,
}

/// Intégration au système choisie à l'installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemOptions {
    pub desktop_shortcut: bool,
    pub start_menu: bool,
    /// Double-clic sur un `.seproj` = ouvrir dans l'éditeur.
    pub file_association: bool,
}

impl Default for SystemOptions {
    fn default() -> Self {
        Self {
            desktop_shortcut: true,
            start_menu: true,
            file_association: true,
        }
    }
}

/// Une version installée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledVersion {
    pub version: String,
    /// Dossier relatif à la racine (`versions/0.1.0`).
    pub dir: String,
    pub components: Vec<String>,
    pub size: u64,
    /// Date d'installation, secondes depuis 1970.
    pub installed_at: u64,
    /// Exécutable principal, relatif au dossier de la version.
    pub main_exe: String,
}

/// Contenu de `install.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallState {
    pub version: u32,
    /// Version utilisée par les raccourcis et le bouton Lancer.
    pub current: Option<String>,
    #[serde(default)]
    pub channel: Channel,
    #[serde(default)]
    pub system: SystemOptions,
    /// Effets animés de l'accueil et de l'installeur.
    #[serde(default = "yes")]
    pub animations: bool,
    /// Vrai si les raccourcis mènent à l'accueil. Jusqu'à la 0.2.1, il y en avait deux : l'éditeur
    /// et « SimpleEngine Setup ».
    #[serde(default)]
    pub one_shortcut: bool,
    #[serde(default)]
    pub versions: Vec<InstalledVersion>,
}

fn yes() -> bool {
    true
}

impl Default for InstallState {
    fn default() -> Self {
        Self {
            version: STATE_VERSION,
            current: None,
            channel: Channel::Stable,
            system: SystemOptions::default(),
            animations: true,
            one_shortcut: false,
            versions: Vec::new(),
        }
    }
}

impl InstallState {
    /// Lit `install.json`. `Ok(None)` si le dossier n'est pas une installation.
    pub fn load(root: &Path) -> Result<Option<Self>> {
        let path = root.join(STATE_FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(SetupError::io(path, e)),
        };
        serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| SetupError::Json {
                context: path.display().to_string(),
                source: e,
            })
    }

    /// Écrit `install.json` (fichier temporaire puis renommage : jamais à moitié écrit).
    pub fn save(&self, root: &Path) -> Result<()> {
        std::fs::create_dir_all(root).map_err(|e| SetupError::io(root, e))?;
        let path = root.join(STATE_FILE);
        let tmp = root.join(format!("{STATE_FILE}.tmp"));
        let text = serde_json::to_string_pretty(self).map_err(|e| SetupError::Json {
            context: STATE_FILE.into(),
            source: e,
        })?;
        std::fs::write(&tmp, text).map_err(|e| SetupError::io(&tmp, e))?;
        std::fs::rename(&tmp, &path).map_err(|e| SetupError::io(&path, e))
    }

    /// La version courante, si elle est installée.
    pub fn current_version(&self) -> Option<&InstalledVersion> {
        let cur = self.current.as_deref()?;
        self.versions.iter().find(|v| v.version == cur)
    }

    /// Cherche une version installée.
    pub fn find(&self, version: &str) -> Result<&InstalledVersion> {
        self.versions
            .iter()
            .find(|v| v.version == version)
            .ok_or_else(|| SetupError::NotInstalled {
                version: version.to_string(),
                installed: self.installed_list(),
            })
    }

    /// Version à utiliser pour un projet fait avec le moteur `engine` (phase 157) : la même
    /// version mineure si elle est installée (la plus récente des correctifs), sinon la
    /// version courante si elle est plus récente que le projet, sinon la plus récente
    /// installée qui sait l'ouvrir. `None` : il faut installer une version plus récente.
    pub fn version_for(&self, engine: &str) -> Option<&InstalledVersion> {
        let Some(wanted) = Version::parse(engine) else {
            return self.current_version();
        };
        let minor = |v: &Version| (v.major, v.minor);
        let mut known: Vec<(Version, &InstalledVersion)> = self
            .versions
            .iter()
            .filter_map(|v| Some((Version::parse(&v.version)?, v)))
            .collect();
        known.sort_by(|a, b| a.0.cmp(&b.0));
        if let Some((_, same)) = known.iter().rfind(|(v, _)| minor(v) == minor(&wanted)) {
            return Some(same);
        }
        self.current_version()
            .filter(|c| Version::parse(&c.version).is_some_and(|v| minor(&v) > minor(&wanted)))
            .or_else(|| {
                known
                    .last()
                    .filter(|(v, _)| minor(v) > minor(&wanted))
                    .map(|(_, v)| *v)
            })
    }

    /// Liste lisible des versions installées.
    pub fn installed_list(&self) -> String {
        if self.versions.is_empty() {
            "aucune".into()
        } else {
            self.versions
                .iter()
                .map(|v| v.version.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        }
    }

    /// Ajoute ou remplace une version.
    pub fn upsert(&mut self, v: InstalledVersion) {
        self.versions.retain(|o| o.version != v.version);
        self.versions.push(v);
        self.versions.sort_by(|a, b| {
            crate::version::Version::parse(&b.version)
                .cmp(&crate::version::Version::parse(&a.version))
        });
    }

    /// Chemin absolu de l'exécutable principal de la version courante.
    pub fn current_exe(&self, root: &Path) -> Option<PathBuf> {
        let v = self.current_version()?;
        Some(root.join(&v.dir).join(&v.main_exe))
    }
}

/// Taille totale d'une installation (toutes versions).
pub fn total_size(state: &InstallState) -> u64 {
    state.versions.iter().map(|v| v.size).sum()
}

/// Dossier d'installation par défaut, pour l'utilisateur courant (aucun droit admin) :
/// - Windows : `%LOCALAPPDATA%\Programs\SimpleEngine` ;
/// - Linux : `$XDG_DATA_HOME/SimpleEngine` ou `~/.local/share/SimpleEngine` ;
/// - macOS : `~/Applications/SimpleEngine`.
pub fn default_root() -> PathBuf {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    if cfg!(windows) {
        env("LOCALAPPDATA")
            .map(|p| p.join("Programs"))
            .or_else(|| env("USERPROFILE").map(|p| p.join("AppData/Local/Programs")))
            .unwrap_or_else(|| PathBuf::from("C:/SimpleEngine"))
            .join(crate::PRODUCT)
    } else if cfg!(target_os = "macos") {
        env("HOME")
            .map(|p| p.join("Applications"))
            .unwrap_or_else(|| PathBuf::from("/tmp"))
            .join(crate::PRODUCT)
    } else {
        env("XDG_DATA_HOME")
            .or_else(|| env("HOME").map(|p| p.join(".local/share")))
            .unwrap_or_else(|| PathBuf::from("/tmp"))
            .join(crate::PRODUCT)
    }
}

/// Dossier d'installation à utiliser au lancement : celui du binaire s'il contient
/// `install.json` (le hub copié dans l'installation), sinon le dossier par défaut.
pub fn detect_root() -> PathBuf {
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        && dir.join(STATE_FILE).is_file()
    {
        return dir;
    }
    default_root()
}

/// Secondes depuis 1970 (0 si l'horloge est avant 1970).
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Taille lisible en français : `412 Mo`, `1,2 Go`.
pub fn human_size(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= 1024.0 * MB {
        format!("{:.1} Go", b / (1024.0 * MB)).replace('.', ",")
    } else if b >= MB {
        format!("{:.0} Mo", b / MB)
    } else if b >= 1024.0 {
        format!("{:.0} Ko", b / 1024.0)
    } else {
        format!("{bytes} o")
    }
}
