//! Dossiers : projets de l'utilisateur, réglages de l'éditeur, installation du moteur.

use std::path::{Path, PathBuf};

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn home() -> Option<PathBuf> {
    if cfg!(windows) {
        env_dir("USERPROFILE")
    } else {
        env_dir("HOME")
    }
}

/// Dossier proposé pour les nouveaux projets : `Documents/SimpleEngine` (ou `SimpleEngine`
/// dans le dossier personnel si `Documents` n'existe pas).
#[must_use]
pub fn default_projects_dir() -> PathBuf {
    let base = home().unwrap_or_else(std::env::temp_dir);
    // OneDrive déplace « Documents » : on prend le premier dossier qui existe.
    ["Documents", "OneDrive/Documents"]
        .iter()
        .map(|d| base.join(d))
        .find(|d| d.is_dir())
        .unwrap_or(base)
        .join("SimpleEngine")
}

/// Dossier des réglages de l'éditeur propres à l'utilisateur (projets récents, configuration
/// MCP hors projet). `SIMPLEENGINE_DATA` le remplace (tests, installation portable).
///
/// - Windows : `%LOCALAPPDATA%\SimpleEngine\editeur`
/// - Linux : `$XDG_DATA_HOME/simpleengine/editeur` ou `~/.local/share/simpleengine/editeur`
/// - macOS : `~/Library/Application Support/SimpleEngine/editeur`
#[must_use]
pub fn data_dir() -> PathBuf {
    if let Some(dir) = env_dir("SIMPLEENGINE_DATA") {
        return dir;
    }
    let base = if cfg!(windows) {
        env_dir("LOCALAPPDATA").map(|d| d.join("SimpleEngine"))
    } else if cfg!(target_os = "macos") {
        home().map(|d| d.join("Library/Application Support/SimpleEngine"))
    } else {
        env_dir("XDG_DATA_HOME")
            .or_else(|| home().map(|d| d.join(".local/share")))
            .map(|d| d.join("simpleengine"))
    };
    base.unwrap_or_else(|| std::env::temp_dir().join("simpleengine"))
        .join("editeur")
}

/// Dossiers parents visités au-dessus de l'exécutable. Les binaires de test de Cargo sont les
/// plus profonds : `target/debug/build/<paquet>/<hash>/out/`.
const ENGINE_ROOT_DEPTH: usize = 8;

fn is_engine_root(dir: &Path) -> bool {
    dir.join("assets/fonts").is_dir() && dir.join("examples").is_dir()
}

/// Racine du moteur qui contient `assets/` et `examples/`, cherchée au-dessus de l'exécutable
/// en cours : le dossier de version installé (`bin/editor`) ou le dépôt (`target/debug/editor`).
/// Compilé en debug avec un dossier `target` hors du dépôt : le dépôt d'origine.
#[must_use]
pub fn engine_root() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors()
        .skip(1)
        .take(ENGINE_ROOT_DEPTH)
        .find(|dir| is_engine_root(dir))
        .map(Path::to_path_buf)
        .or_else(|| {
            let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            (cfg!(debug_assertions) && is_engine_root(&repo)).then_some(repo)
        })
}
