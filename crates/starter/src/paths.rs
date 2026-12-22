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

/// `src` : un paquet Cargo (`crates/editor`) a aussi ses polices et ses `examples`.
fn is_engine_root(dir: &Path) -> bool {
    dir.join("assets/fonts").is_dir() && dir.join("examples").is_dir() && !dir.join("src").exists()
}

fn engine_root_above(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .take(ENGINE_ROOT_DEPTH + 1)
        .find(|dir| is_engine_root(dir))
        .map(Path::to_path_buf)
}

/// Racine du moteur, qui contient `assets/` et `examples/`. Cherchée au-dessus du paquet lancé
/// par Cargo (`cargo run`, `cargo test`), puis de l'exécutable en cours : le dossier de version
/// installé (`bin/editor`) ou le dépôt (`target/debug/editor`). Avec un dossier `target` hors
/// du dépôt : au-dessus du dossier courant, puis (en debug seulement) le dépôt d'origine. Un
/// exécutable distribué ne contient donc pas le chemin du dépôt où il a été compilé.
#[must_use]
pub fn engine_root() -> Option<PathBuf> {
    [
        env_dir("CARGO_MANIFEST_DIR"),
        std::env::current_exe().ok(),
        std::env::current_dir().ok(),
    ]
    .into_iter()
    .flatten()
    .find_map(|path| engine_root_above(&path))
    .or_else(source_root)
}

#[cfg(debug_assertions)]
fn source_root() -> Option<PathBuf> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    is_engine_root(&repo).then_some(repo)
}

#[cfg(not(debug_assertions))]
fn source_root() -> Option<PathBuf> {
    None
}

/// Dossier `assets/` du moteur, ou `assets` dans le dossier courant s'il est introuvable.
#[must_use]
pub fn engine_assets() -> PathBuf {
    engine_root().unwrap_or_default().join("assets")
}

/// Copie dans un projet un fichier ou un dossier fourni avec le moteur (personnages, modèles de
/// foule…) s'il n'y est pas déjà ; les fichiers présents ne sont jamais remplacés. `rel` :
/// chemin relatif aux assets. Rend le nombre de fichiers copiés, 0 si le moteur est introuvable.
///
/// # Errors
/// Lecture ou écriture impossible.
pub fn bring_engine_asset(project_assets: &Path, rel: &str) -> std::io::Result<usize> {
    copy_missing(&engine_assets().join(rel), &project_assets.join(rel))
}

fn copy_missing(from: &Path, to: &Path) -> std::io::Result<usize> {
    if from.is_dir() {
        let mut copied = 0;
        for entry in std::fs::read_dir(from)? {
            let name = entry?.file_name();
            copied += copy_missing(&from.join(&name), &to.join(&name))?;
        }
        return Ok(copied);
    }
    if !from.is_file() || to.exists() {
        return Ok(0);
    }
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::copy(from, to)?;
    Ok(1)
}
