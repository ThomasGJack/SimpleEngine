//! **SimpleEngine Setup** — l'installeur officiel de SimpleEngine, made by SimpleGames.
//!
//! Un seul binaire fait tout :
//! - **installeur** : avec une charge utile (archive zip collée à la fin de l'exécutable),
//!   il installe SimpleEngine pour l'utilisateur courant, sans droits administrateur ;
//! - **hub** : copié dans le dossier d'installation, il met à jour depuis les releases
//!   GitHub, répare (vérification SHA-256), installe d'autres versions côte à côte et
//!   désinstalle proprement ;
//! - **empaqueteur** : `--pack` fabrique l'installeur et l'archive portable d'une version.
//!
//! L'interface (écrans Braise, Atelier et Hub) est dessinée en rendu logiciel
//! (`tiny-skia` + `softbuffer`) : aucun GPU n'est nécessaire pour installer.

pub mod error;
pub mod install;
pub mod pack;
pub mod payload;
pub mod releases;
pub mod state;
pub mod system;
pub mod ui;
pub mod version;

pub use error::{Result, SetupError};

/// Nom du produit installé.
pub const PRODUCT: &str = "SimpleEngine";
/// Éditeur affiché partout (fenêtre, panneau de configuration Windows, propriétés du binaire).
pub const PUBLISHER: &str = "SimpleGames";
/// Dépôt GitHub qui publie les releases.
pub const GITHUB_REPO: &str = "ThomasGJack/SimpleEngine";
/// Version de cet installeur (celle du workspace).
pub const SETUP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Icône officielle (tuile arrondie SE, 256 px), kit `assets/branding/`.
pub const ICON_PNG: &[u8] =
    include_bytes!("../../../assets/branding/png/icone_tuile/icone_tuile_256.png");
/// Icône officielle au format Windows (16 à 256 px).
pub const ICON_ICO: &[u8] = include_bytes!("../../../assets/branding/windows/simpleengine.ico");

/// Cible de la machine courante, telle qu'elle apparaît dans les noms d'archives
/// (`SimpleEngine-0.1.0-windows-x64.zip`).
pub fn current_target() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "windows-x64",
        ("windows", "aarch64") => "windows-arm64",
        ("linux", "x86_64") => "linux-x64",
        ("linux", "aarch64") => "linux-arm64",
        ("macos", "aarch64") => "macos-arm64",
        ("macos", _) => "macos-x64",
        _ => "unknown",
    }
}

/// Nom du binaire de l'installeur une fois copié dans le dossier d'installation.
pub fn setup_exe_name() -> &'static str {
    if cfg!(windows) {
        "SimpleEngine Setup.exe"
    } else {
        "simpleengine-setup"
    }
}
