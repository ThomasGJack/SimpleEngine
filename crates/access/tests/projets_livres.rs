//! Tout ce que le moteur livre (écrans, modèles de jeu, exemples) passe sa propre vérification
//! d'accessibilité.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

fn assets_of(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path().join("assets"))
        .filter(|p| p.is_dir())
        .collect();
    out.sort();
    out
}

#[test]
fn everything_shipped_with_the_engine_is_accessible() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut projects = vec![root.join("assets")];
    projects.extend(assets_of(&root.join("crates/starter/templates")));
    projects.extend(assets_of(&root.join("examples")));
    assert!(projects.len() > 8, "{projects:?}");
    let mut found = Vec::new();
    for project in &projects {
        for f in se_access::audit_project(project) {
            found.push(format!(
                "{} · {} : {} → {}",
                project.display(),
                f.place,
                f.problem,
                f.fix
            ));
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}
