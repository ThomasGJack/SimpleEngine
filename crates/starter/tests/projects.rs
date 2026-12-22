//! Création de projet depuis chaque modèle, liste des récents, copie des exemples.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use se_build::ProjectFile;
use se_starter::{
    RecentProjects, StarterError, TEMPLATES, copy_example, create_project, example, examples,
    folder_name, planned_dir, project_file_in, project_name, template,
};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_starter_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn files(dir: &Path, root: &Path, out: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, root, out);
        } else {
            let rel = path.strip_prefix(root).unwrap();
            out.insert(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

#[test]
fn every_template_file_is_embedded() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
    for t in &TEMPLATES {
        let mut on_disk = BTreeSet::new();
        files(&root.join(t.id), &root.join(t.id), &mut on_disk);
        let listed: BTreeSet<String> = t.files.iter().map(|f| f.path.to_owned()).collect();
        let missing: Vec<_> = on_disk
            .difference(&listed)
            .filter(|p| *p != "apercu.png")
            .collect();
        assert!(
            missing.is_empty(),
            "{} : fichiers absents de src/templates.rs : {missing:?}",
            t.id
        );
    }
}

#[test]
fn each_template_gives_a_valid_project() {
    let parent = temp("create");
    for (i, t) in TEMPLATES.iter().enumerate() {
        let name = format!("Mon jeu \"{i}\" été");
        let created = create_project(&name, &parent, t.id).unwrap();
        let project = ProjectFile::load(&created.file).unwrap();
        assert_eq!(project.name, name);
        assert_eq!(project.executable_name(), format!("MonJeu{i}T"));
        let assets = project.assets_dir(&created.dir);
        assert!(assets.join(&project.start_scene).is_file(), "{}", t.id);
        if let Some(multiplayer) = &project.multiplayer {
            assert!(assets.join(&multiplayer.server).is_file());
        }
        assert_eq!(project_name(&created.file).unwrap(), name);
        assert_eq!(project_file_in(&created.dir).unwrap(), created.file);
        // Tous les chemins cités par la scène existent dans le projet.
        let scene = std::fs::read_to_string(assets.join(&project.start_scene)).unwrap();
        for word in scene.split('"') {
            let known = [".png", ".glb", ".ogg"].iter().any(|e| word.ends_with(e));
            if known {
                assert!(assets.join(word).is_file(), "{} : « {word} » absent", t.id);
            }
            if word.ends_with(".luau") {
                assert!(assets.join("scripts").join(word).is_file(), "{word}");
            }
        }
        // Les sprites éditables s'ouvrent et correspondent à leur image.
        let mut all = BTreeSet::new();
        files(&assets, &assets, &mut all);
        for rel in all.iter().filter(|f| f.ends_with(".sesprite")) {
            let text = std::fs::read_to_string(assets.join(rel)).unwrap();
            let doc = se_pixel::SpriteDoc::from_json(&text, rel).unwrap();
            assert!(doc.width() > 0 && all.contains(&rel.replace(".sesprite", ".png")));
        }
    }
    std::fs::remove_dir_all(&parent).unwrap();
}

#[test]
fn bad_requests_explain_what_to_do() {
    let parent = temp("errors");
    let err = create_project("Jeu", &parent, "course").unwrap_err();
    assert!(err.to_string().contains("plateforme-2d"), "{err}");
    assert!(template("collecte-3d").is_ok());
    assert!(matches!(
        create_project(" ./ ", &parent, "plateforme-2d"),
        Err(StarterError::BadName(_))
    ));
    create_project("Jeu", &parent, "plateforme-2d").unwrap();
    let err = create_project("Jeu", &parent, "plateforme-2d").unwrap_err();
    assert!(err.to_string().contains("existe déjà"), "{err}");
    // Un dossier vide convient.
    std::fs::create_dir(parent.join("Vide")).unwrap();
    assert!(planned_dir("Vide", &parent).is_ok());
    // Un dossier relatif créait le projet dans le dossier où tourne l'éditeur.
    let err = create_project("Jeu", "caisse".as_ref(), "plateforme-2d").unwrap_err();
    assert!(err.to_string().contains("dossier complet"), "{err}");
    assert!(!std::path::Path::new("caisse").exists());
    std::fs::remove_dir_all(&parent).unwrap();
}

#[test]
fn folder_names_are_safe_on_windows() {
    assert_eq!(folder_name("Mon jeu : l'été").unwrap(), "Mon jeu - l'été");
    assert_eq!(folder_name("con").unwrap(), "Jeu con");
    assert_eq!(folder_name("fin.").unwrap(), "fin");
    assert!(folder_name("???").is_err());
}

#[test]
fn recent_projects_stay_ordered_and_limited() {
    let dir = temp("recent");
    let file = dir.join("reglages/projets.json");
    assert!(RecentProjects::load(&file).projects.is_empty());
    for i in 0..15 {
        RecentProjects::remember(&file, &format!("jeu {i}"), &dir.join(format!("{i}"))).unwrap();
    }
    let mut list = RecentProjects::remember(&file, "jeu 9", &dir.join("9")).unwrap();
    assert_eq!(list.projects.len(), se_starter::RECENT_LIMIT);
    assert_eq!(list.projects[0].name, "jeu 9");
    assert_eq!(list.projects[1].name, "jeu 14");
    assert!(!list.projects[0].exists(), "dossier sans .seproj");
    assert!(list.remove(&dir.join("9")) && !list.remove(&dir.join("9")));
    std::fs::write(&file, "{abîmé").unwrap();
    assert!(RecentProjects::load(&file).projects.is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn every_example_has_a_project_file_and_is_copied() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let list = examples(&root);
    let folders = std::fs::read_dir(root.join("examples"))
        .unwrap()
        .filter(|e| e.as_ref().unwrap().path().is_dir())
        .count();
    assert_eq!(
        list.len(),
        folders,
        "un .seproj par exemple : {:?}",
        list.iter().map(|e| &e.id).collect::<Vec<_>>()
    );
    let parent = temp("examples");
    for e in &list {
        assert!(!e.description.is_empty(), "{} : description absente", e.id);
        let file = project_file_in(&e.dir).unwrap();
        let project = ProjectFile::load(&file).unwrap();
        assert!(
            project
                .assets_dir(&e.dir)
                .join(&project.start_scene)
                .is_file(),
            "{}",
            e.id
        );
        let first = copy_example(e, &parent).unwrap();
        let second = copy_example(e, &parent).unwrap();
        assert_ne!(first.dir, second.dir);
        assert!(ProjectFile::load(&second.file).is_ok());
    }
    let err = example(&root, "tetris").unwrap_err().to_string();
    assert!(err.contains("pong"), "{err}");
    std::fs::remove_dir_all(&parent).unwrap();
}
