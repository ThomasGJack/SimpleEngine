//! Un exécutable compilé pour être distribué ne contient aucun chemin de la machine.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

use se_build::{BuildError, PrivatePaths};

/// Petit projet Rust sans dépendance dont la panique cite le chemin d'un fichier absolu.
fn write_project(dir: &Path) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let outside = dir.join("jeu.rs");
    std::fs::write(
        &outside,
        "pub fn check(n: usize) { assert!(n < 100, \"trop d'arguments : {n}\"); }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/main.rs"),
        format!(
            "#[path = {:?}]\nmod jeu;\nfn main() {{ jeu::check(std::env::args().count()); }}\n",
            outside
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"essai\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n",
    )
    .unwrap();
}

fn compile(dir: &Path, target: &str, private: Option<&PrivatePaths>) -> PathBuf {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command
        .current_dir(dir)
        .args(["build", "--release", "--offline", "--quiet"])
        .env("CARGO_TARGET_DIR", dir.join(target))
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS");
    if let Some(private) = private {
        private.apply(&mut command, &[]);
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    dir.join(target)
        .join("release")
        .join(format!("essai{}", std::env::consts::EXE_SUFFIX))
}

#[test]
fn distributed_executables_do_not_name_the_account() {
    // L'espace est voulu : « C:\Users\Jo Doe » est un dossier personnel courant.
    let home = std::env::temp_dir().join(format!("se compte prive {}", std::process::id()));
    let dir = home.join("projet");
    write_project(&dir);
    let private = PrivatePaths::new([(home.clone(), "~"), (dir.clone(), "simpleengine")]);

    let plain = compile(&dir, "brut", None);
    assert!(
        matches!(private.check(&plain), Err(BuildError::PrivatePath { .. })),
        "le contrôle doit voir le chemin d'une compilation ordinaire"
    );
    private
        .check(&compile(&dir, "propre", Some(&private)))
        .unwrap();
    std::fs::remove_dir_all(&home).unwrap();
}

/// `env!("CARGO_MANIFEST_DIR")` écrit le chemin du dépôt dans le binaire, et aucune option du
/// compilateur ne le remplace.
#[test]
fn engine_sources_do_not_embed_the_repository_path() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    // Chemin gardé en debug seulement (`#[cfg(debug_assertions)]`).
    let allowed = ["starter/src/paths.rs"];
    let mut stack: Vec<PathBuf> = std::fs::read_dir(&crates)
        .unwrap()
        .map(|e| e.unwrap().path().join("src"))
        .filter(|p| p.is_dir())
        .collect();
    let mut found = Vec::new();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let shown = path.display().to_string().replace('\\', "/");
            let text = std::fs::read_to_string(&path).unwrap();
            let code = text.split("#[cfg(test)]").next().unwrap_or_default();
            if code.contains("env!(\"CARGO_MANIFEST_DIR\")")
                && !allowed.iter().any(|a| shown.ends_with(a))
                && !shown.ends_with("tests.rs")
            {
                found.push(shown);
            }
        }
    }
    assert!(
        found.is_empty(),
        "utiliser se_starter::engine_root() ou engine_assets() dans : {found:#?}"
    );
}
