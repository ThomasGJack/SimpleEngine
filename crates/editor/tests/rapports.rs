//! Phase 226 : la fenêtre « Rapports et statistiques », et ce qu'une IA peut en voir.
#![allow(clippy::unwrap_used)]

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use editor::headless::HeadlessEditor;
use editor::reports::Reports;
use editor::state::EditorState;
use egui::PointerButton;
use se_creator::server::CreatorServer;
use se_creator::{CreatorApi, ENGINE_GAME};
use se_mcp::{Permission, ToolContent};
use serde_json::{Value, json};

const WINDOW: (u32, u32) = (1280, 860);

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_rapports_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Éditeur relié à `url`, sur l'écran d'accueil ou dans un projet.
fn open(dir: &Path, url: &str, welcome: bool) -> HeadlessEditor {
    let mut state = EditorState::new(dir.join("brouillon"), dir.join("mcp.toml")).unwrap();
    state.recent_file = dir.join("projets.json");
    state.projects_dir = dir.to_path_buf();
    if !welcome {
        let name = format!("Projet {}", dir.read_dir().unwrap().count());
        state.create_project(&name, dir, "vide").unwrap();
    }
    let reports = Reports::open_at(url, dir, &dir.join("crashes")).unwrap();
    state.reports = Some(Box::new(reports));
    let mut editor = HeadlessEditor::new(state, WINDOW).unwrap();
    if welcome {
        editor.ui.welcome.show();
    }
    editor.frames(4).unwrap();
    editor
}

fn click(editor: &mut HeadlessEditor, label: &str) {
    let at = editor
        .widgets()
        .iter()
        .find(|w| w.label == label && w.role != egui::accesskit::Role::Label)
        .unwrap_or_else(|| panic!("« {label} » absent"))
        .rect
        .center();
    editor.click_at(at, PointerButton::Primary, 1).unwrap();
    editor.frames(3).unwrap();
}

fn shows(editor: &HeadlessEditor, label: &str) -> bool {
    editor.widgets().iter().any(|w| w.label.contains(label))
}

fn shoot(editor: &mut HeadlessEditor, name: &str) {
    if let Some(dir) = std::env::var_os("SE_SHOT_DIR") {
        editor.frames(60).unwrap();
        editor
            .save_screenshot(&Path::new(&dir).join(format!("{name}.png")))
            .unwrap();
    }
}

fn status(editor: &mut HeadlessEditor) -> Value {
    let answer = editor.state.run_tool("reports_status", json!({})).unwrap();
    let [ToolContent::Text(text)] = answer.as_slice() else {
        panic!("un texte attendu");
    };
    serde_json::from_str(text).unwrap()
}

/// Serveur qui compte seulement les connexions.
fn listener() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(AtomicUsize::new(0));
    let count = seen.clone();
    std::thread::spawn(move || {
        while listener.accept().is_ok() {
            count.fetch_add(1, Ordering::SeqCst);
        }
    });
    (url, seen)
}

#[test]
fn both_choices_start_refused_and_an_ai_can_only_read_them() {
    let dir = folder("ia");
    let (url, seen) = listener();
    let mut editor = open(&dir, &url, false);
    let before = status(&mut editor);
    for (key, value) in [
        ("available", true),
        ("crashes", false),
        ("usage", false),
        ("answered", false),
    ] {
        assert_eq!(before[key], value, "{before:#}");
    }
    assert!(before["preview"]["crashes"][0]["backtrace"].is_string());
    assert_eq!(before["preview"]["usage"]["version"], 1);

    // Aucun outil ne parle de ces choix, sauf celui qui les lit.
    let defs: Vec<_> = se_mcp::tool_defs()
        .into_iter()
        .chain(editor::mcp_tools::editor_tool_defs())
        .collect();
    let about: Vec<_> = defs
        .iter()
        .filter(|d| d.name.starts_with("reports_"))
        .collect();
    let tool = defs.iter().find(|d| d.name == "reports_status").unwrap();
    assert!(tool.permission == Permission::Read);
    assert_eq!(tool.schema["properties"], json!({}));
    assert!(
        about.iter().all(|d| d.permission == Permission::Read),
        "un outil change les rapports"
    );
    // Des arguments inventés ne changent rien.
    let _ = editor.state.run_tool(
        "reports_status",
        json!({ "crashes": true, "usage": true, "enable": true }),
    );
    let after = status(&mut editor);
    assert_eq!(
        (&after["crashes"], &after["usage"]),
        (&json!(false), &json!(false))
    );
    editor.state.reports.as_mut().unwrap().close();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(seen.load(Ordering::SeqCst), 0, "connexion sans accord");
    // Un éditeur sans fenêtre n'a pas de lien du tout.
    editor.state.reports = None;
    assert_eq!(status(&mut editor)["available"], false);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_person_chooses_sees_the_preview_and_can_erase_everything() {
    let dir = folder("choix");
    let server =
        CreatorServer::start(&dir.join("serveur"), "127.0.0.1:0".parse().unwrap()).unwrap();
    let token = server.register(ENGINE_GAME).unwrap();
    let team = CreatorApi::new(&server.url(), ENGINE_GAME, Some(&token)).unwrap();
    let mut editor = open(&dir, &server.url(), false);
    click(&mut editor, "Paramètres");
    click(&mut editor, "Rapports et statistiques…");
    shoot(&mut editor, "rapports-refuses");
    assert!(shows(&editor, "Gardé 90 jours"));

    // Un seul choix : l'autre reste refusé.
    click(&mut editor, "Statistiques d'usage");
    let now = status(&mut editor);
    assert_eq!(
        (&now["crashes"], &now["usage"]),
        (&json!(false), &json!(true))
    );
    editor.state.used("Luxmètre");
    click(&mut editor, "Statistiques");
    click(&mut editor, "Actualiser l'aperçu");
    let now = status(&mut editor);
    assert_eq!(now["preview"]["usage"]["tools"]["Luxmètre"], 1, "{now:#}");
    shoot(&mut editor, "rapports-statistiques");
    editor.state.reports.as_mut().unwrap().close();
    let board = team.dashboard(30, 7).unwrap();
    assert_eq!(board["players"], 1, "{board:#}");

    // Au lancement suivant, le choix est gardé ; l'effacement vide le serveur.
    let mut editor = open(&dir, &server.url(), false);
    assert_eq!(status(&mut editor)["usage"], true);
    click(&mut editor, "Paramètres");
    click(&mut editor, "Rapports et statistiques…");
    click(&mut editor, "Effacer mes données");
    let start = Instant::now();
    loop {
        let reports = editor.state.reports.as_mut().unwrap();
        reports.frame(0.016, 1);
        if !reports.link().is_erasing() {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(team.dashboard(30, 7).unwrap()["players"], 0);
    let now = status(&mut editor);
    assert_eq!(
        (&now["crashes"], &now["usage"]),
        (&json!(false), &json!(false))
    );
    editor.frames(3).unwrap();
    assert!(shows(&editor, "Rien de ce PC n'est sur le serveur."));
    drop(server);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_question_comes_once_and_only_when_a_server_exists() {
    let dir = folder("accueil");
    let (url, seen) = listener();
    let mut editor = open(&dir, &url, true);
    shoot(&mut editor, "rapports-accueil");
    assert!(shows(&editor, "Non merci"));
    click(&mut editor, "Non merci");
    assert!(!shows(&editor, "Non merci"));
    assert!(
        !shows(&open(&dir, &url, true), "Non merci"),
        "question reposée"
    );
    // Pas de serveur : rien n'est demandé, et la fenêtre le dit.
    let mut editor = open(&folder("absent"), "", true);
    assert!(!shows(&editor, "Non merci"));
    editor.ui.reports.show();
    editor.frames(3).unwrap();
    assert!(shows(&editor, "La réception n'est pas encore ouverte"));
    shoot(&mut editor, "rapports-sans-serveur");
    click(&mut editor, "Plantages et journaux");
    assert_eq!(status(&mut editor)["crashes"], false);
    assert_eq!(seen.load(Ordering::SeqCst), 0);
    let _ = std::fs::remove_dir_all(&dir);
}
