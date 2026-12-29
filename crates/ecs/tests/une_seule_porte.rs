//! Phase 218 : l'ECS d'origine n'est cité que dans `se_ecs`. Tout le reste du dépôt passe par
//! cette porte, pour que le moteur puisse changer d'ECS sans toucher à ses crates.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

/// Nom refusé, quelle que soit la casse (`bevy_ecs`, `BevyError`…).
const NAME: &str = "bevy";

/// Dossiers jamais relus : la porte, les briques recopiées, ce qui est produit.
/// `crates/page/patched` : briques recopiées par `scripts/moteur-navigateur.sh`, ignorées par git.
const SKIPPED: [&str; 6] = [
    "crates/ecs",
    "crates/page/patched",
    "vendor",
    "target",
    ".git",
    "node_modules",
];

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Code Rust et `Cargo.toml` du dépôt, hors [`SKIPPED`].
fn sources(root: &Path, dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            let relative = path.strip_prefix(root).unwrap();
            let skipped = SKIPPED
                .iter()
                .any(|s| relative == Path::new(s) || relative.file_name() == Some(s.as_ref()));
            // Un `CACHEDIR.TAG` marque un dossier de compilation, même sous un autre nom.
            if !skipped && !path.join("CACHEDIR.TAG").exists() {
                sources(root, &path, found);
            }
        } else if kind.is_file()
            && (path.extension().is_some_and(|e| e == "rs")
                || path.file_name().is_some_and(|n| n == "Cargo.toml"))
        {
            found.push(path);
        }
    }
}

/// Lignes fautives d'un fichier : numéro et texte.
fn mentions(text: &str) -> Vec<(usize, &str)> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| line.to_lowercase().contains(NAME))
        .map(|(i, line)| (i + 1, line.trim()))
        .collect()
}

#[test]
fn only_se_ecs_names_the_original_ecs() {
    let root = repo();
    let mut files = Vec::new();
    sources(&root, &root, &mut files);
    assert!(files.len() > 1_000, "{} fichiers lus", files.len());
    let mut found = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap();
        let name = file.strip_prefix(&root).unwrap().display().to_string();
        for (line, text) in mentions(&text) {
            found.push(format!("{name}:{line} : {text}"));
        }
    }
    assert!(
        found.is_empty(),
        "l'ECS d'origine ne se cite que dans crates/ecs :\n{}\n\n\
         Écrire à la place `se_ecs::…` (`use se_ecs::world::World;`, \
         `use se_ecs::component::Component;`), `se_ecs.workspace = true` dans le Cargo.toml, et \
         « l'ECS » dans un commentaire. S'il manque un nom, l'ajouter dans \
         crates/ecs/src/door.rs.",
        found.join("\n")
    );
}

#[test]
fn a_deliberate_mention_is_seen() {
    let code = "use se_ecs::world::World;\nuse bevy_ecs::entity::Entity;\nfn f(_: BevyError) {}\n";
    let lines: Vec<_> = mentions(code).iter().map(|(n, _)| *n).collect();
    assert_eq!(lines, [2, 3]);
    assert_eq!(mentions("bevy_ecs.workspace = true").len(), 1);
}

/// La licence de l'ECS d'origine demande que ses auteurs restent cités : la liste livrée avec
/// chaque jeu exporté les donne.
#[test]
fn exported_games_still_credit_the_original_authors() {
    let list = std::fs::read_to_string(repo().join("crates/build/data/licences/tiers.json"));
    assert!(list.unwrap().contains("\"bevy_ecs\""));
}
