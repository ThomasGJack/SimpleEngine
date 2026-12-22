//! Phase 61 : builds Linux, macOS (`.app`) et Steam Deck sans compiler le runtime.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use se_build::{BuildOptions, DistPlatform, build, mount_pak};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_build_pf_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn project(root: &Path) -> PathBuf {
    std::fs::create_dir_all(root.join("assets/scenes")).unwrap();
    std::fs::write(root.join("assets/scenes/main.sescene"), "{\"version\":1}").unwrap();
    let path = root.join("jeu.seproj");
    std::fs::write(
        &path,
        "version = 1\nname = \"Mon Jeu & Co\"\ngame_version = \"1.2.0\"\n\
         start_scene = \"scenes/main.sescene\"\n[steam]\napp_id = 480\n",
    )
    .unwrap();
    path
}

fn build_for(name: &str, platform: DistPlatform) -> (PathBuf, se_build::BuildReport) {
    let root = temp(name);
    let runtime = root.join("client");
    std::fs::write(&runtime, b"fake exe").unwrap();
    let out = root.join("dist");
    let report = build(&BuildOptions {
        project: project(&root),
        out: out.clone(),
        steam: false,
        target: None,
        platform: Some(platform),
        runtime: Some(runtime),
        workspace: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
        optimize: false,
    })
    .unwrap();
    (root, report)
}

#[test]
fn macos_build_is_an_app_bundle() {
    let (root, report) = build_for("macos", DistPlatform::MacOs);
    let out = root.join("dist");
    let contents = out.join("game/Mon_Jeu___Co.app/Contents");
    assert_eq!(report.executable, contents.join("MacOS/Mon_Jeu___Co"));
    assert!(report.executable.is_file());
    assert!(contents.join("Resources/LICENCES.txt").is_file());
    let plist = std::fs::read_to_string(contents.join("Info.plist")).unwrap();
    assert!(
        plist.contains("<string>Mon Jeu &amp; Co</string>"),
        "{plist}"
    );
    assert!(plist.contains("<string>1.2.0</string>"));
    assert!(plist.contains("CFBundleIconFile"));
    // Jeu en solo : aucune raison de demander le micro.
    assert!(!plist.contains("NSMicrophoneUsageDescription"));
    assert!(contents.join("Resources/icon.icns").is_file());
    let pak = contents.join("Resources/data.sepak");
    assert!(!out.join("game/data.sepak").exists());
    let mounted = mount_pak(&pak, &root.join("cache")).unwrap();
    assert_eq!(mounted.project.name, "Mon Jeu & Co");
    let app = std::fs::read_to_string(out.join("steam/app_build_480.vdf")).unwrap();
    assert!(app.contains("\"483\"") && app.contains("../game/"), "{app}");
    assert!(out.join("steam/upload.sh").is_file());
    assert!(report.summary().contains("plateforme : macos"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn linux_and_steam_deck_share_the_linux_depot() {
    for (name, platform) in [
        ("linux", DistPlatform::Linux),
        ("deck", DistPlatform::SteamDeck),
    ] {
        let (root, report) = build_for(name, platform);
        let out = root.join("dist");
        assert!(out.join("game/data.sepak").is_file());
        assert!(report.executable.is_file());
        assert!(out.join("game/Mon_Jeu___Co.desktop").is_file());
        assert!(out.join("steam/depot_build_482.vdf").is_file());
        let upload = std::fs::read_to_string(out.join("steam/upload.sh")).unwrap();
        assert!(upload.starts_with("#!/bin/sh") && upload.contains("builder_linux"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&report.executable)
                .unwrap()
                .permissions()
                .mode();
            assert!(mode & 0o111 != 0, "exécutable sans droit d'exécution");
        }
        // Sous Windows, le rapport ne sert qu'au test des droits ci-dessus (Unix).
        #[cfg(not(unix))]
        let _ = &report;
        let checklist = out.join("game/steam_deck.txt");
        assert_eq!(checklist.is_file(), platform == DistPlatform::SteamDeck);
        let _ = std::fs::remove_dir_all(&root);
    }
}
