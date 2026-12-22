//! « Brancher une IA » de bout en bout : les réglages écrits pour un logiciel lancent le vrai
//! programme de l'éditeur, qui rejoint l'éditeur ouvert. Aucun jeton n'en sort.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use editor::guides::AiStatus;
use editor::guides::check::{Problem, TRY_TIME, try_link};
use editor::guides::software::{LinkProgram, Machine, Software, Wiring};
use editor::state::EditorState;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_brancher_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Éditeur ouvert sur un projet qui a ses propres jetons, comme après un double-clic.
fn editor(dir: &Path) -> EditorState {
    let mut state =
        EditorState::new(dir.join("jeu"), dir.join("jeu/.simpleengine/mcp.toml")).unwrap();
    state.link_dir = dir.join("liaison");
    state.recent_file = dir.join("projets.json");
    state.mcp_config.port = 0;
    state.start_mcp();
    assert_eq!(state.ai_status(), AiStatus::Ready);
    state
}

fn program(dir: &Path) -> LinkProgram {
    LinkProgram {
        path: env!("CARGO_BIN_EXE_editor").into(),
        dir: Some(dir.join("liaison")),
    }
}

/// Essaie le branchement pendant que l'éditeur tourne.
fn attempt(state: &mut EditorState, dir: &Path, software: Software) -> Result<usize, Problem> {
    let command = software.command(&program(dir));
    let (tx, rx) = channel();
    std::thread::spawn(move || tx.send(try_link(&command, TRY_TIME)));
    let end = Instant::now() + TRY_TIME + Duration::from_secs(5);
    while Instant::now() < end {
        state.update(Duration::from_millis(20));
        if let Ok(result) = rx.try_recv() {
            return result;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("l'essai ne s'est pas terminé");
}

/// Tous les textes des fichiers de `dir`, sauf `mcp.toml`.
fn texts(dir: &Path) -> String {
    let mut all = String::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            all += &texts(&path);
        } else if path.file_name().is_some_and(|n| n != "mcp.toml") {
            all += &std::fs::read_to_string(&path).unwrap_or_default();
        }
    }
    all
}

#[test]
fn a_wired_software_reaches_the_open_editor_and_loses_access_when_removed() {
    let dir = folder("complet");
    let mut state = editor(&dir);
    let machine = Machine::sandbox(&dir.join("ordinateur"));
    let program = program(&dir);

    // Sans l'accord de la personne : refusé.
    assert!(attempt(&mut state, &dir, Software::Cursor).is_err());

    state.allow_software(Software::Cursor).unwrap();
    Software::Cursor.connect(&machine, &program).unwrap();
    assert_eq!(Software::Cursor.wiring(&machine, &program), Wiring::Done);
    let short = attempt(&mut state, &dir, Software::Cursor).unwrap();
    assert!((20..=40).contains(&short), "{short} outils");

    state.allow_software(Software::ClaudeCode).unwrap();
    let all = attempt(&mut state, &dir, Software::ClaudeCode).unwrap();
    assert!(all > 300, "{all} outils");

    // Un essai n'est pas une IA branchée.
    assert!(!state.ai_connected());

    // Le jeton reste dans le fichier de l'utilisateur, nulle part ailleurs.
    let config = se_mcp::McpConfig::load_or_create(&dir.join("liaison/mcp.toml")).unwrap();
    let written = texts(&dir);
    for client in config.clients.iter().chain(&state.mcp_config.clients) {
        assert!(!written.contains(&client.token), "jeton de {}", client.name);
    }

    state.forbid_software(Software::Cursor).unwrap();
    Software::Cursor.disconnect(&machine).unwrap();
    assert!(attempt(&mut state, &dir, Software::Cursor).is_err());
    state.stop_mcp();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_closed_editor_is_explained() {
    let dir = folder("ferme");
    let mut state = editor(&dir);
    state.allow_software(Software::Codex).unwrap();
    state.stop_mcp();
    let problem = try_link(&Software::Codex.command(&program(&dir)), TRY_TIME).unwrap_err();
    assert!(!problem.title().is_empty() && !problem.advice().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
