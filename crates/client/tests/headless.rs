//! Validation phase 2 : le binaire `client --headless` tourne 600 ticks puis s'arrête
//! proprement, et la scène resauvegardée est identique au fichier d'origine.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::process::Command;

fn scene_1000() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenes/sprites_1000.sescene")
}

fn run_client(args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_client"))
        .args(args)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "client en échec ({}) :\n{stdout}\n{stderr}",
        output.status
    );
    stdout
}

#[test]
fn headless_600_ticks_then_identical_save() {
    let scene = scene_1000();
    let saved = std::env::temp_dir().join(format!("se_phase2_{}.sescene", std::process::id()));
    let stdout = run_client(&[
        scene.to_str().unwrap(),
        "--headless",
        "--ticks",
        "600",
        "--fast",
        "--save",
        saved.to_str().unwrap(),
    ]);
    assert!(stdout.contains("1000 entités"), "{stdout}");
    assert!(stdout.contains("headless : 600 ticks"), "{stdout}");
    assert!(stdout.contains("arrêt propre"), "{stdout}");

    let original = std::fs::read(&scene).unwrap();
    let resaved = std::fs::read(&saved).unwrap();
    let _ = std::fs::remove_file(&saved);
    assert!(
        original == resaved,
        "la scène resauvegardée diffère de l'originale"
    );
}

#[test]
fn headless_realtime_respects_tick_rate() {
    let scene = scene_1000();
    let started = std::time::Instant::now();
    // 600 ticks à 200 Hz : 3 s en temps réel.
    let stdout = run_client(&[
        scene.to_str().unwrap(),
        "--headless",
        "--ticks",
        "600",
        "--tick-rate",
        "200",
    ]);
    assert!(stdout.contains("headless : 600 ticks"), "{stdout}");
    assert!(
        started.elapsed().as_secs_f64() >= 2.9,
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn bad_scene_gives_readable_error() {
    let output = Command::new(env!("CARGO_BIN_EXE_client"))
        .args(["introuvable.sescene", "--headless", "--ticks", "1"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("impossible de lire « introuvable.sescene »"),
        "{stderr}"
    );
}
