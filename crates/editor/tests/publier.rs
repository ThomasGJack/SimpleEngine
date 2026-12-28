//! Validation phase 214 dans l'éditeur : le menu Exporter ouvre la page du jeu, la vérification
//! pose la question, le « oui » donne un lien qui s'ouvre. Le service est celui d'essai, sur ce PC.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use editor::headless::HeadlessEditor;
use editor::state::EditorState;
use egui::PointerButton;
use egui::accesskit::Role;
use se_mcp::PublishDesk;
use se_publish::{Desk, PageSheet, State};
use serde_json::json;

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::copy(from, to).unwrap();
}

fn sees(e: &HeadlessEditor, label: &str) -> bool {
    e.widgets().iter().any(|w| w.label.contains(label))
}

fn click(e: &mut HeadlessEditor, label: &str) {
    let found = e
        .widgets()
        .iter()
        .rfind(|w| w.label == label && w.role != Role::Label);
    let pos = found.map(|w| w.rect.center()).unwrap_or_else(|| {
        let seen: Vec<_> = e.widgets().iter().map(|w| w.label.as_str()).collect();
        panic!("« {label} » absent : {seen:?}")
    });
    e.click_at(pos, PointerButton::Primary, 1).unwrap();
    e.frames(3).unwrap();
}

fn until(e: &mut HeadlessEditor, label: &str) {
    let start = Instant::now();
    while !sees(e, label) {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "« {label} » n'arrive pas"
        );
        e.frame().unwrap();
        std::thread::sleep(Duration::from_millis(10));
    }
    e.frames(3).unwrap();
}

/// `SE_CAPTURES=dossier` garde les images de la fenêtre.
fn capture(e: &mut HeadlessEditor, name: &str) {
    if let Some(dir) = std::env::var_os("SE_CAPTURES") {
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        e.save_screenshot(&dir.join(format!("{name}.png"))).unwrap();
    }
}

#[test]
fn a_beginner_gets_a_link_in_four_clicks() {
    let bin = std::env::current_exe().unwrap();
    let name = format!("client{}", std::env::consts::EXE_SUFFIX);
    let Some(player) = bin
        .ancestors()
        .map(|dir| dir.join(&name))
        .find(|p| p.is_file())
    else {
        eprintln!("ignoré : construire d'abord le jeu (cargo build -p client)");
        return;
    };
    let dir = std::env::temp_dir().join(format!("se_publier_editeur_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // Une installation avec le vrai jeu et un faux moteur pour navigateur.
    let runtime = dir.join("moteur/bin/runtime");
    copy(&player, &runtime.join(&name));
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../page/web");
    for entry in std::fs::read_dir(web).unwrap().flatten() {
        copy(
            &entry.path(),
            &runtime.join("navigateur").join(entry.file_name()),
        );
    }
    for name in ["se_page.js", "se_page.wasm.gz"] {
        std::fs::write(runtime.join("navigateur").join(name), name).unwrap();
    }
    let created = se_starter::create_project("La forêt des pièces", &dir, "plateforme-2d").unwrap();

    let mut state = EditorState::new(dir.join("assets"), dir.join("mcp.toml")).unwrap();
    state.recent_file = dir.join("projets.json");
    let desk = Desk::new(&dir.join("utilisateur"), &dir.join("moteur"));
    state
        .engine
        .world
        .insert_resource(PublishDesk(desk.clone()));
    state.open_project(&created.file).unwrap();
    let mut e = HeadlessEditor::new(state, (1280, 800)).unwrap();
    e.frames(5).unwrap();

    click(&mut e, "Exporter");
    click(&mut e, "Publier…");
    assert!(sees(&e, "La forêt des pièces") && sees(&e, "Qui peut y jouer"));
    capture(&mut e, "page");
    // La page est longue : la suite est plus bas, les boutons restent en vue.
    assert!(sees(&e, "Vérifier le jeu"));
    let middle = egui::pos2(640.0, 400.0);
    e.scroll(middle, -2000.0).unwrap();
    click(&mut e, "Prendre l'image du jeu");
    assert!(!PageSheet::open(&created.file).unwrap().image.is_empty());

    click(&mut e, "Vérifier le jeu");
    until(&mut e, "Oui, publier");
    capture(&mut e, "question");
    // Une IA ne répond pas à la place de la personne.
    let State::Waiting { plan } = desk.state() else {
        panic!("{:?}", desk.state())
    };
    let yes = json!({ "request": plan.id, "confirm": true });
    let refused = e.state.run_tool("publish_game", yes).unwrap_err();
    assert!(refused.contains("rien n'est parti"), "{refused}");
    assert!(PageSheet::open(&created.file).unwrap().published.is_none());

    click(&mut e, "Oui, publier");
    until(&mut e, "Copier le lien");
    capture(&mut e, "lien");
    let known = PageSheet::open(&created.file).unwrap().published.unwrap();
    assert!(!known.game.is_empty());

    // Retirer demande deux clics.
    click(&mut e, "Retour à la page du jeu");
    until(&mut e, "Retirer le jeu…");
    capture(&mut e, "en-ligne");
    click(&mut e, "Retirer le jeu…");
    click(&mut e, "Oui, retirer");
    let start = Instant::now();
    while PageSheet::open(&created.file).unwrap().published.is_some() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "le jeu n'est pas retiré"
        );
        e.frame().unwrap();
    }
    drop(e);
    drop(desk);
    let _ = std::fs::remove_dir_all(&dir);
}
