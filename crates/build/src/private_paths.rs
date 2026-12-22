//! Aucun chemin personnel dans un exécutable distribué.
//!
//! Le compilateur écrit dans le binaire le chemin de chaque fichier source (messages de panique,
//! `__FILE__` du C++) : `C:\Users\<compte>\.cargo\registry\…`. Le nom du compte de la personne
//! qui compile partirait donc avec son jeu. [`PrivatePaths`] remplace ces dossiers par des noms
//! neutres à la compilation, puis relit l'exécutable produit pour le vérifier.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use crate::BuildError;

/// Séparateur des options dans `CARGO_ENCODED_RUSTFLAGS` (accepte les espaces, contrairement à
/// `RUSTFLAGS`).
const FLAG_SEPARATOR: &str = "\u{1f}";

/// Au plus autant de chemins cités dans un message d'erreur.
const SHOWN_LEAKS: usize = 5;

/// Dossiers de la machine qui compile, avec le nom neutre écrit à leur place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrivatePaths {
    /// Du plus général au plus précis : `rustc` applique la dernière règle qui convient.
    dirs: Vec<(PathBuf, &'static str)>,
}

impl PrivatePaths {
    /// Dossiers de cette machine : dossier personnel, Cargo, rustup, moteur (`workspace`) et
    /// dossier `target` s'il est ailleurs.
    #[must_use]
    pub fn of_this_machine(workspace: &Path) -> Self {
        let env = |name: &str| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let home = std::env::home_dir().filter(|h| !h.as_os_str().is_empty());
        let in_home = |name: &str| home.as_ref().map(|h| h.join(name));
        let absolute = |p: &Path| std::path::absolute(p).ok();
        Self::new(
            [
                (home.clone(), "~"),
                (env("CARGO_HOME").or_else(|| in_home(".cargo")), "cargo"),
                (env("RUSTUP_HOME").or_else(|| in_home(".rustup")), "rustup"),
                (absolute(workspace), "simpleengine"),
                (env("CARGO_TARGET_DIR").and_then(|p| absolute(&p)), "target"),
            ]
            .into_iter()
            .filter_map(|(dir, name)| dir.map(|d| (d, name))),
        )
    }

    /// Dossiers donnés, du plus général au plus précis. Un dossier qui passe par un lien est
    /// ajouté sous ses deux noms ; une racine (`/`, `C:\`) est ignorée.
    #[must_use]
    pub fn new(dirs: impl IntoIterator<Item = (PathBuf, &'static str)>) -> Self {
        let mut all: Vec<(PathBuf, &'static str)> = Vec::new();
        for (dir, name) in dirs {
            let real = dir.canonicalize().ok().map(|p| without_verbatim(&p));
            for path in [Some(dir), real].into_iter().flatten() {
                if depth(&path) > 0 && !all.iter().any(|(p, _)| *p == path) {
                    all.push((path, name));
                }
            }
        }
        Self { dirs: all }
    }

    /// Options `rustc` (`--remap-path-prefix`).
    #[must_use]
    pub fn rustc_flags(&self) -> Vec<String> {
        self.dirs
            .iter()
            .map(|(dir, name)| format!("--remap-path-prefix={}={name}", dir.display()))
            .collect()
    }

    /// Variables d'environnement d'un `cargo build` sans chemin personnel : Rust, puis C et C++
    /// (Luau, cryptographie). `extra` : options `rustc` en plus. Les options déjà présentes dans
    /// l'environnement sont gardées.
    #[must_use]
    pub fn cargo_env(&self, extra: &[&str]) -> Vec<(&'static str, OsString)> {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        let mut rust: Vec<String> = match var("CARGO_ENCODED_RUSTFLAGS") {
            Some(flags) => flags.split(FLAG_SEPARATOR).map(str::to_owned).collect(),
            None => var("RUSTFLAGS")
                .unwrap_or_default()
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
        };
        rust.extend(extra.iter().map(|f| (*f).to_owned()));
        rust.extend(self.rustc_flags());
        let mut env = vec![("CARGO_ENCODED_RUSTFLAGS", rust.join(FLAG_SEPARATOR).into())];

        let joined = |name: &str, flags: &[String]| -> OsString {
            var(name)
                .into_iter()
                .chain(flags.iter().cloned())
                .collect::<Vec<_>>()
                .join(" ")
                .into()
        };
        if cfg!(windows) {
            // Lue par cl.exe lui-même, quel que soit le script qui le lance.
            let flags: Vec<String> = self
                .dirs
                .iter()
                .rev()
                .map(|(dir, _)| format!("/d1trimfile:\"{}\"", dir.display()))
                .collect();
            env.push(("CL", joined("CL", &flags)));
        } else {
            let flags = self.clang_flags();
            env.push(("CFLAGS", joined("CFLAGS", &flags)));
            env.push(("CXXFLAGS", joined("CXXFLAGS", &flags)));
            // Le crate `cc` respecte alors les guillemets (dossier avec un espace).
            env.push(("CC_SHELL_ESCAPED_FLAGS", "1".into()));
        }
        env
    }

    /// Options de clang et gcc (`-ffile-prefix-map`), entre guillemets.
    #[must_use]
    pub fn clang_flags(&self) -> Vec<String> {
        self.dirs
            .iter()
            .map(|(dir, name)| format!("'-ffile-prefix-map={}={name}'", dir.display()))
            .collect()
    }

    /// Prépare une commande `cargo` avec [`Self::cargo_env`].
    pub fn apply(&self, cargo: &mut Command, extra: &[&str]) {
        cargo.envs(self.cargo_env(extra));
    }

    /// Chemins personnels encore présents dans `data`, sans doublon. Les majuscules, le sens des
    /// barres et l'UTF-16 de Windows ne changent rien.
    #[must_use]
    pub fn find(&self, data: &[u8]) -> Vec<String> {
        let data = normalized(data);
        let mut found = Vec::new();
        for (dir, _) in &self.dirs {
            // `/root` ne désigne personne et peut être cité par une bibliothèque.
            if depth(dir) < 2 {
                continue;
            }
            let mut needle = normalized(dir.to_string_lossy().as_bytes());
            needle.push(b'/');
            let mut at = 0;
            while let Some(i) = data[at..]
                .windows(needle.len())
                .position(|w| w == needle.as_slice())
            {
                let start = at + i;
                let text: String = data[start..]
                    .iter()
                    .take(120)
                    .take_while(|b| b.is_ascii_graphic() || **b == b' ')
                    .map(|b| char::from(*b))
                    .collect();
                if !found.contains(&text) {
                    found.push(text);
                }
                at = start + needle.len();
            }
        }
        found
    }

    /// Relit un exécutable et refuse qu'il contienne un chemin personnel.
    ///
    /// # Errors
    /// [`BuildError::PrivatePath`] avec des exemples, [`BuildError::Io`] si le fichier est
    /// illisible.
    pub fn check(&self, file: &Path) -> Result<(), BuildError> {
        let data = std::fs::read(file).map_err(|e| BuildError::io(file, &e))?;
        let found = self.find(&data);
        if found.is_empty() {
            return Ok(());
        }
        Err(BuildError::PrivatePath {
            path: file.display().to_string(),
            count: found.len(),
            examples: found[..found.len().min(SHOWN_LEAKS)].join("\n  "),
        })
    }
}

/// Nombre de dossiers sous la racine.
fn depth(path: &Path) -> usize {
    path.components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count()
}

/// `canonicalize` rend `\\?\C:\…` sous Windows, une forme que le compilateur n'écrit pas.
fn without_verbatim(path: &Path) -> PathBuf {
    path.to_str()
        .and_then(|s| s.strip_prefix(r"\\?\"))
        .filter(|s| !s.starts_with("UNC"))
        .map_or_else(|| path.to_path_buf(), PathBuf::from)
}

/// Minuscules, `/` seul comme séparateur (`\\` échappé compris), sans les zéros de l'UTF-16.
fn normalized(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for byte in data {
        match byte {
            0 => {}
            b'/' | b'\\' => {
                if out.last() != Some(&b'/') {
                    out.push(b'/');
                }
            }
            b => out.push(b.to_ascii_lowercase()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn windows_paths() -> PrivatePaths {
        // Écrit avec `/` : les tests tournent aussi sous Linux.
        PrivatePaths::new([
            (PathBuf::from("C:/Users/Jo Doe"), "~"),
            (PathBuf::from("C:/Users/Jo Doe/.cargo"), "cargo"),
        ])
    }

    #[test]
    fn finds_every_way_of_writing_a_path() {
        let paths = windows_paths();
        let utf16: Vec<u8> = r"C:\Users\Jo Doe\jeu"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        for text in [
            br"xx C:\Users\Jo Doe\.cargo\registry\src\lib.rs".to_vec(),
            br#""C:\\Users\\Jo Doe\\.cargo\\lapi.cpp", 325"#.to_vec(),
            b"c:/users/jo doe/projet/main.rs".to_vec(),
            utf16,
        ] {
            assert!(!paths.find(&text).is_empty(), "{text:?}");
        }
        assert!(paths.find(br"cargo\registry\src\lib.rs").is_empty());
        assert!(paths.find(br"C:\Users\Jo Doering\x").is_empty());
    }

    #[test]
    fn rust_flags_go_from_general_to_precise() {
        assert_eq!(
            windows_paths().rustc_flags(),
            [
                "--remap-path-prefix=C:/Users/Jo Doe=~",
                "--remap-path-prefix=C:/Users/Jo Doe/.cargo=cargo",
            ]
        );
    }

    #[test]
    fn roots_are_ignored() {
        assert!(
            PrivatePaths::new([(PathBuf::from("/"), "~")])
                .dirs
                .is_empty()
        );
    }
}
