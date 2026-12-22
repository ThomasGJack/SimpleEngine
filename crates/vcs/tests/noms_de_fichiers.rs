//! Chaque fichier du dépôt doit pouvoir être récupéré sous Windows et macOS.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

/// Ce qui empêche Windows de créer `path`, s'il y a lieu.
fn refused_by_windows(path: &str) -> Option<String> {
    for part in path.split('/') {
        if let Some(c) = part
            .chars()
            .find(|c| c.is_control() || "<>:\"|?*\\".contains(*c))
        {
            return Some(format!("caractère {c:?} interdit"));
        }
        if part.ends_with(['.', ' ']) {
            return Some("nom terminé par un point ou une espace".to_owned());
        }
        let stem = part.split('.').next().unwrap_or_default().to_lowercase();
        let device = matches!(stem.trim_end(), "con" | "prn" | "aux" | "nul")
            || stem
                .strip_prefix("com")
                .or_else(|| stem.strip_prefix("lpt"))
                .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit());
        if device {
            return Some(format!("« {stem} » est réservé"));
        }
    }
    None
}

#[test]
fn forbidden_names_are_recognised() {
    for bad in [
        "crates/editor/{\"a\": 1}/jeu.seproj",
        "a/b:c",
        "a/quoi ?.md",
        "a/fin.",
        "a/fin /b",
        "aux.rs",
        "a/COM1",
    ] {
        assert!(refused_by_windows(bad).is_some(), "{bad}");
    }
    for good in ["a/été {1}.png", ".github/ci.yml", "console.rs", "a/com10"] {
        assert_eq!(refused_by_windows(good), None, "{good}");
    }
}

#[test]
fn every_file_of_the_repository_can_exist_on_windows() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // Fichiers suivis, et nouveaux fichiers pas encore ajoutés.
    let listed = Command::new("git")
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .current_dir(&root)
        .output();
    let Some(out) = listed.ok().filter(|o| o.status.success()) else {
        eprintln!("pas de dépôt Git ici : rien à vérifier");
        return;
    };
    let text = String::from_utf8(out.stdout).unwrap();
    let mut seen = BTreeMap::new();
    let mut problems = Vec::new();
    for path in text.split('\0').filter(|p| !p.is_empty()) {
        if let Some(why) = refused_by_windows(path) {
            problems.push(format!("{path} : {why}"));
        }
        if let Some(other) = seen.insert(path.to_lowercase(), path)
            && other != path
        {
            problems.push(format!(
                "{path} : ne diffère de « {other} » que par la casse"
            ));
        }
    }
    assert!(
        problems.is_empty(),
        "{} fichier(s) impossible(s) à récupérer sous Windows :\n{}",
        problems.len(),
        problems.join("\n")
    );
}
