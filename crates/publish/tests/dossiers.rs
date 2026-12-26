//! Exporte les trois modèles (2D, 3D, voiture) pour les ouvrir dans un navigateur :
//! `SE_PAGES=dossier SE_MOTEUR=target/moteur-navigateur cargo test -p se_publish --test dossiers`
//! puis `node crates/page/tests/jouer.mjs dossier/plateforme-2d`.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use se_publish::{Engine, PageSheet, export};

#[test]
fn the_templates_are_exported() {
    let Some(out) = std::env::var_os("SE_PAGES").map(PathBuf::from) else {
        eprintln!("ignoré : SE_PAGES non défini");
        return;
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let engine = std::env::var_os("SE_MOTEUR")
        .map_or_else(|| Engine::find(&root), |dir| Engine::open(&root.join(dir)));
    let engine = engine.unwrap();
    let projects = out.join("projets");
    for template in ["plateforme-2d", "collecte-3d", "jeu-de-voiture"] {
        let dir = se_starter::planned_dir(template, &projects).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let project = se_starter::create_project(template, &projects, template)
            .unwrap()
            .file;
        let sheet = PageSheet::open(&project).unwrap();
        let to = (out.join(template), None);
        let report = export(&project, &sheet, &engine, &root, (&to.0, to.1)).unwrap();
        eprintln!(
            "{template} : {:.1} Mo, {sheet:?}",
            report.download_bytes as f64 / 1e6
        );
    }
}
