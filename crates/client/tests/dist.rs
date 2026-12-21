//! Validation phase 16 : le dossier produit par `sebuild` se lance seul, loin du dépôt :
//! l'exe trouve `data.sepak` à côté de lui, l'extrait dans le cache du joueur et lance la
//! scène de départ.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::process::Command;

use se_build::{BuildOptions, build};

#[test]
fn distributed_folder_runs_on_its_own() {
    let root = std::env::temp_dir().join(format!("se_phase16_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let report = build(&BuildOptions {
        project: workspace.join("demo.seproj"),
        out: root.join("dist"),
        steam: false,
        target: None,
        platform: None,
        runtime: Some(PathBuf::from(env!("CARGO_BIN_EXE_client"))),
        workspace,
        optimize: true,
    })
    .unwrap();
    assert_eq!(report.project.name, "SimpleEngine Démo");

    // « Autre PC » : dossier utilisateur vide, lancement depuis un dossier quelconque.
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let run = || {
        let output = Command::new(&report.executable)
            .args(["--headless", "--ticks", "40", "--fast"])
            .current_dir(&root)
            .env("HOME", &home)
            .env("LOCALAPPDATA", &home)
            .env_remove("XDG_DATA_HOME")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(
            output.status.success(),
            "{stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        stdout
    };
    let first = run();
    assert!(first.contains("jeu « SimpleEngine Démo » 0.1.0"), "{first}");
    assert!(first.contains("extraite dans"), "{first}");
    assert!(first.contains("1000 entités"), "{first}");
    assert!(first.contains("40 ticks"), "{first}");
    let second = run();
    assert!(
        second.contains("cache « "),
        "second lancement : cache réutilisé\n{second}"
    );
    let _ = std::fs::remove_dir_all(&root);
}
