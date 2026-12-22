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

/// Un projet neuf, sans scène : son dossier suffit, la partie s'ouvre vide pour l'IA, et le
/// fichier MCP créé porte le bon port.
#[test]
fn an_empty_project_opens_for_an_ai() {
    let dir = std::env::temp_dir().join(format!("se_projet_vide_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::write(
        dir.join("jeu.seproj"),
        "version = 1\nname = \"Neuf\"\nstart_scene = \"scenes/a.sescene\"\n",
    )
    .unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let config = dir.join("mcp.toml");
    let (port, project) = (port.to_string(), dir.to_str().unwrap());
    let args = ["--project", project, "--headless", "--ticks", "5", "--fast"];
    let mut with_ai = args.to_vec();
    with_ai.extend(["--mcp", "--mcp-port", &port, "--mcp-config"]);
    with_ai.push(config.to_str().unwrap());
    let stdout = run_client(&with_ai);
    assert!(stdout.contains("la partie commence vide"), "{stdout}");
    let written = std::fs::read_to_string(&config).unwrap();
    assert!(written.contains(&format!("port = {port}")), "{written}");

    // Sans IA pour la construire, la scène manquante reste une erreur.
    let output = Command::new(env!("CARGO_BIN_EXE_client"))
        .args(args)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let _ = std::fs::remove_dir_all(dir);
}
