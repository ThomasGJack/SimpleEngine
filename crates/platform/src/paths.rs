//! Dossiers utilisateur du jeu, sans dépendance externe.
//!
//! - Windows : `%LOCALAPPDATA%\SimpleEngine\<jeu>`
//! - Linux : `$XDG_DATA_HOME/simpleengine/<jeu>` ou `~/.local/share/simpleengine/<jeu>`
//! - macOS : `~/Library/Application Support/SimpleEngine/<jeu>`
//! - repli : dossier temporaire du système.

use std::path::PathBuf;

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn base_dir() -> PathBuf {
    if cfg!(windows) {
        if let Some(dir) = env_dir("LOCALAPPDATA") {
            return dir.join("SimpleEngine");
        }
    } else if cfg!(target_os = "macos") {
        if let Some(home) = env_dir("HOME") {
            return home.join("Library/Application Support/SimpleEngine");
        }
    } else if let Some(dir) = env_dir("XDG_DATA_HOME") {
        return dir.join("simpleengine");
    } else if let Some(home) = env_dir("HOME") {
        return home.join(".local/share/simpleengine");
    }
    std::env::temp_dir().join("simpleengine")
}

/// Nom de dossier sûr pour `game`.
fn folder(game: &str) -> String {
    let cleaned: String = game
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

/// Dossier des données du joueur (réglages, succès hors Steam).
#[must_use]
pub fn user_data_dir(game: &str) -> PathBuf {
    base_dir().join(folder(game))
}

/// Dossier de cache (archives `.sepak` extraites), effaçable sans perte.
#[must_use]
pub fn cache_dir(game: &str) -> PathBuf {
    user_data_dir(game).join("cache")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_name_is_sanitized() {
        let dir = user_data_dir("Mon jeu/../x");
        let last = dir.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(last, "Mon_jeu____x");
        assert!(cache_dir("a").ends_with("a/cache") || cache_dir("a").ends_with("a\\cache"));
    }
}
