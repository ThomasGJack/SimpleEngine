//! Validation phase 60 : le pipeline d'assets réduit le jeu de démo d'au moins 40 % et le jeu
//! distribué se lance toujours (scène chargée, toutes les images résolues et décodables).
//!
//! Base de comparaison : le build de la phase 16 (tous les assets, archive deflate), obtenu
//! avec `optimize: false`.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::process::Command;

use se_build::{BuildOptions, build, mount_pak};

#[test]
fn pipeline_shrinks_demo_by_40_percent_and_game_still_runs() {
    let root = std::env::temp_dir().join(format!("se_phase60_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let options = |optimize: bool, out: &str| BuildOptions {
        project: workspace.join("demo.seproj"),
        out: root.join(out),
        steam: false,
        target: None,
        platform: None,
        runtime: Some(PathBuf::from(env!("CARGO_BIN_EXE_client"))),
        workspace: workspace.clone(),
        optimize,
    };
    let before = build(&options(false, "avant")).unwrap();
    let after = build(&options(true, "apres")).unwrap();
    let (a, b) = (before.pak.pak_bytes, after.pak.pak_bytes);
    #[allow(clippy::cast_precision_loss)]
    let drop = 100.0 * (1.0 - b as f64 / a as f64);
    println!("data.sepak : {a} octets → {b} octets (−{drop:.1} %)");
    print!("{}", after.summary());
    assert!(drop >= 40.0, "baisse de {drop:.1} % seulement");
    let pipeline = after.pipeline.as_ref().unwrap();
    assert!(!pipeline.removed.is_empty());
    assert!(pipeline.missing.is_empty(), "{:?}", pipeline.missing);

    // Les images de la scène de départ existent dans l'archive et se décodent.
    let mounted = mount_pak(&after.game_dir.join("data.sepak"), &root.join("cache")).unwrap();
    let scene = std::fs::read_to_string(mounted.start_scene()).unwrap();
    let value: serde_json::Value = serde_json::from_str(&scene).unwrap();
    let mut images = std::collections::BTreeSet::new();
    for e in value["entities"].as_array().unwrap() {
        if let Some(img) = e["components"]["Sprite"]["image"].as_str() {
            images.insert(img.to_owned());
        }
    }
    assert!(!images.is_empty());
    for img in &images {
        let data = se_render::ImageData::from_file(mounted.assets_dir().join(img)).unwrap();
        assert!(data.width() > 0, "{img}");
    }

    // Le jeu optimisé se lance seul et charge ses 1000 entités.
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let output = Command::new(&after.executable)
        .args(["--headless", "--ticks", "20", "--fast"])
        .current_dir(&root)
        .env("HOME", &home)
        .env("LOCALAPPDATA", &home)
        .env_remove("XDG_DATA_HOME")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(stdout.contains("1000 entités"), "{stdout}");
    let _ = std::fs::remove_dir_all(&root);
}
