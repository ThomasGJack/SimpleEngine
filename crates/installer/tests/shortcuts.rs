//! Linux : un seul raccourci, vers l'accueil, y compris après une mise à jour faite par la 0.2.1.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::process::{Command, Output};

use installer::state::{InstallState, InstalledVersion};

fn setup(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_simpleengine-setup"))
        .args(args)
        .env("HOME", home)
        .env_remove("XDG_DATA_HOME")
        .output()
        .unwrap()
}

#[test]
fn old_shortcuts_become_one() {
    let home = std::env::temp_dir().join(format!("se-raccourci-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let root = home.join("Simple Engine");
    let apps = home.join(".local/share/applications");
    let desk = home.join("Desktop");
    for d in [&root, &apps, &desk] {
        std::fs::create_dir_all(d).unwrap();
    }
    let mut state = InstallState {
        current: Some("0.2.0".into()),
        ..InstallState::default()
    };
    state.upsert(InstalledVersion {
        version: "0.2.0".into(),
        dir: "versions/0.2.0".into(),
        components: Vec::new(),
        size: 0,
        installed_at: 0,
        main_exe: "bin/editor".into(),
    });
    state.save(&root).unwrap();
    // Ce que laissait la 0.2.1 ; le raccourci du bureau, lui, a été retiré exprès.
    std::fs::write(apps.join("simpleengine.desktop"), "Exec=bin/editor").unwrap();
    std::fs::write(apps.join("simpleengine-setup.desktop"), "Exec=setup").unwrap();

    let dir = root.display().to_string();
    let out = setup(&home, &["--one-shortcut", "--dir", &dir]);
    assert!(out.status.success(), "{out:?}");
    let menu = std::fs::read_to_string(apps.join("simpleengine.desktop")).unwrap();
    assert!(
        menu.contains("Simple Engine/simpleengine-setup\""),
        "{menu}"
    );
    assert!(!apps.join("simpleengine-setup.desktop").exists());
    assert!(!desk.join("simpleengine.desktop").exists(), "retiré exprès");
    assert!(InstallState::load(&root).unwrap().unwrap().one_shortcut);

    // Déjà fait : plus rien ne change.
    std::fs::write(apps.join("simpleengine.desktop"), "à moi").unwrap();
    assert!(
        setup(&home, &["--one-shortcut", "--dir", &dir])
            .status
            .success()
    );
    let menu = std::fs::read_to_string(apps.join("simpleengine.desktop")).unwrap();
    assert_eq!(menu, "à moi");
    std::fs::remove_dir_all(home).unwrap();
}
