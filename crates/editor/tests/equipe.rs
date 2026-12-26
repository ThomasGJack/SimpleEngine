//! Validation phase 221 dans l'éditeur : une personne invitée colle son lien, choisit son mot de
//! passe et voit ses projets ; son IA les voit aussi, sans jamais recevoir de secret. Le serveur
//! d'équipe est un vrai, en connexion chiffrée.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use editor::headless::HeadlessEditor;
use editor::state::EditorState;
use editor::team::{Entry, TeamLink};
use egui::accesskit::Role;
use egui::{Key, Modifiers, PointerButton, Pos2};
use se_mcp::ToolContent;
use se_team::client::TeamClient;
use se_team::{Team, TeamConfig, TeamServer};
use serde_json::{Value, json};

const PASSWORD: &str = "tortue-parapluie-42";

fn server(root: &Path) -> (TeamServer, TeamClient) {
    let config = TeamConfig {
        address: "127.0.0.1".into(),
        bind: [127, 0, 0, 1].into(),
        port: 0,
        ..TeamConfig::default()
    };
    let server = TeamServer::start(Arc::new(Team::open(root).unwrap()), config).unwrap();
    let address = se_team::client::ServerAddress::parse(&server.addr().to_string()).unwrap();
    let mut admin = TeamClient::connect(&address, server.fingerprint()).unwrap();
    let code = server.team().new_setup_code().unwrap();
    let setup =
        json!({ "code": code, "team": "Studio Loutre", "name": "Thomas", "password": PASSWORD });
    admin.call("POST", "/setup", Some(&setup)).unwrap();
    admin.sign_in("Thomas", PASSWORD, "", "essai").unwrap();
    (server, admin)
}

fn post(c: &TeamClient, path: &str, body: Value) -> Value {
    c.call("POST", path, Some(&body)).unwrap()
}

fn editor(dir: &Path) -> HeadlessEditor {
    let mut state = EditorState::new(dir.join("assets"), dir.join("mcp.toml")).unwrap();
    state.recent_file = dir.join("projets.json");
    let mut editor = HeadlessEditor::new(state, (1280, 800)).unwrap();
    editor.frames(5).unwrap();
    editor
}

fn tool(s: &mut EditorState, name: &str, args: Value) -> Result<String, String> {
    s.run_tool(name, args).map(|out| match out.first() {
        Some(ToolContent::Text(t)) => t.clone(),
        _ => String::new(),
    })
}

fn place(e: &HeadlessEditor, label: &str) -> Option<Pos2> {
    e.widgets()
        .iter()
        .rfind(|w| w.label == label && w.role != Role::Label)
        .map(|w| w.rect.center())
}

fn click(e: &mut HeadlessEditor, label: &str) {
    let pos = place(e, label).unwrap_or_else(|| {
        let seen: Vec<_> = e.widgets().iter().map(|w| w.label.as_str()).collect();
        panic!("« {label} » absent : {seen:?}")
    });
    e.click_at(pos, PointerButton::Primary, 1).unwrap();
    e.frames(3).unwrap();
}

/// Tape dans le champ à droite de `name`, en remplaçant son contenu.
fn fill(e: &mut HeadlessEditor, name: &str, text: &str) {
    let label = e
        .widgets()
        .iter()
        .rfind(|w| w.label == name && w.role == Role::Label)
        .unwrap_or_else(|| panic!("« {name} » absent"))
        .rect;
    let edit = e
        .widgets()
        .iter()
        .filter(|w| matches!(w.role, Role::TextInput | Role::PasswordInput))
        .filter(|w| w.rect.left() > label.right())
        .filter(|w| w.rect.y_range().contains(label.center().y))
        .min_by(|a, b| a.rect.left().total_cmp(&b.rect.left()))
        .unwrap_or_else(|| panic!("champ « {name} » absent"))
        .rect
        .center();
    e.click_at(edit, PointerButton::Primary, 1).unwrap();
    e.key(Key::A, Modifiers::COMMAND).unwrap();
    e.type_text(text).unwrap();
    e.frames(2).unwrap();
}

fn until(e: &mut HeadlessEditor, what: &str, done: impl Fn(&HeadlessEditor) -> bool) {
    let start = Instant::now();
    while !done(e) {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "délai dépassé : {what} ({:?})",
            e.state.team.error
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
fn a_guest_joins_the_team_and_sees_the_projects() {
    let dir = std::env::temp_dir().join(format!("se_equipe_editeur_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (server, admin) = server(&dir.join("serveur"));
    let project = post(
        &admin,
        "/projects",
        json!({ "name": "La forêt perdue", "description": "Aventure en 3D, chapitre 1" }),
    );
    post(&admin, "/projects", json!({ "name": "Projet secret" }));
    let made = post(&admin, "/accounts", json!({ "name": "Léa" }));
    let key = made["key"].as_str().unwrap_or("léa").to_owned();
    let link = format!(
        "https://{}/#invitation={}&empreinte={}",
        server.addr(),
        made["code"].as_str().unwrap(),
        server.fingerprint()
    );
    admin
        .call(
            "PUT",
            &format!(
                "/projects/{}/members/{key}",
                project["id"].as_str().unwrap()
            ),
            Some(&json!({ "role": "developpeur" })),
        )
        .unwrap();

    let mut e = editor(&dir);
    let refused = tool(&mut e.state, "team_status", json!({})).unwrap_err();
    assert!(refused.contains("menu Fichier"), "{refused}");

    // L'IA ouvre la fenêtre remplie ; la personne choisit son mot de passe.
    tool(&mut e.state, "team_connect", json!({ "link": link })).unwrap();
    e.frames(4).unwrap();
    fill(&mut e, "Mot de passe à choisir", PASSWORD);
    fill(&mut e, "Encore une fois", "autre chose");
    click(&mut e, "Rejoindre l'équipe");
    assert!(e.state.team.saved().is_none(), "mots de passe différents");
    fill(&mut e, "Encore une fois", PASSWORD);
    capture(&mut e, "editeur-01-lien");
    click(&mut e, "Rejoindre l'équipe");
    until(&mut e, "entrée dans l'équipe", |e| {
        e.state.team.view().is_some()
    });
    e.frames(3).unwrap();
    capture(&mut e, "editeur-02-projets");
    let view = e.state.team.view().unwrap();
    assert_eq!(view["projects"].as_array().unwrap().len(), 1, "{view}");
    assert_eq!(view["projects"][0]["name"], "La forêt perdue");

    // Son IA voit la même chose, sans jeton ni mot de passe, et ne crée pas de projet.
    let seen = tool(&mut e.state, "team_status", json!({})).unwrap();
    assert!(seen.contains("La forêt perdue") && !seen.contains("Projet secret"));
    let token = e.state.team.saved().unwrap().token.clone();
    assert!(!seen.contains(&token) && !seen.contains(PASSWORD));
    let refused = tool(&mut e.state, "team_project_create", json!({ "name": "X" })).unwrap_err();
    assert!(refused.contains("administrateur"), "{refused}");
    let journal = format!("{:?}", e.state.mcp_log);
    assert!(!journal.contains(&token) && !journal.contains(PASSWORD));

    // Un autre lancement de l'éditeur retrouve l'équipe sans mot de passe.
    let mut again = TeamLink::new(dir.join("equipe.json"));
    again.refresh();
    let start = Instant::now();
    while again.view().is_none() {
        again.poll();
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "{:?}",
            again.error
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    click(&mut e, "Quitter ce serveur d'équipe");
    until(&mut e, "déconnexion", |e| !e.state.team.busy());
    assert!(!dir.join("equipe.json").exists());
    assert_eq!(e.state.team.error, None);

    // Retour avec l'adresse, le port, le nom et le mot de passe : l'empreinte est montrée avant
    // que le mot de passe ne parte.
    let port = server.addr().port().to_string();
    fill(&mut e, "Adresse", "127.0.0.1");
    fill(&mut e, "Port", &port);
    fill(&mut e, "Nom", "Léa");
    fill(&mut e, "Mot de passe", PASSWORD);
    capture(&mut e, "editeur-03-compte");
    click(&mut e, "Se connecter à l'équipe");
    until(&mut e, "empreinte", |e| {
        place(e, "C'est bien mon serveur").is_some()
    });
    capture(&mut e, "editeur-04-empreinte");
    click(&mut e, "C'est bien mon serveur");
    until(&mut e, "connexion", |e| e.state.team.view().is_some());

    // Le jeton retiré depuis le serveur ne laisse rien derrière lui.
    admin
        .call("DELETE", &format!("/accounts/{key}"), None)
        .unwrap();
    click(&mut e, "Relire les projets");
    until(&mut e, "accès retiré", |e| e.state.team.saved().is_none());
    assert!(!dir.join("equipe.json").exists());
    drop(e);
    drop(server);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_assistant_opens_filled_but_launches_nothing() {
    let dir = std::env::temp_dir().join(format!("se_equipe_assistant_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut e = editor(&dir);
    let args = json!({ "host": "51.15.1.2", "user": "debian" });
    let said = tool(&mut e.state, "team_install_command", args).unwrap();
    assert!(said.starts_with("ssh -t debian@51.15.1.2 "), "{said}");
    let bad = json!({ "host": "x; rm -rf /" });
    assert!(tool(&mut e.state, "team_install_command", bad).is_err());
    e.frames(4).unwrap();
    assert!(place(&e, "Installer par ssh").is_some());
    capture(&mut e, "editeur-05-assistant");
    drop(e);
    std::fs::remove_dir_all(&dir).unwrap();
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let to = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), to).unwrap();
        }
    }
}

/// Éditeur d'une personne, sur son propre PC (son propre dossier), déjà connectée.
fn at_home(dir: &Path, server: &TeamServer, project: Option<&Path>, name: &str) -> HeadlessEditor {
    let mut e = editor(dir);
    e.state.projects_dir = dir.join("projets");
    if let Some(project) = project {
        e.state.open_project(project).unwrap();
    }
    let address = se_team::client::ServerAddress::parse(&server.addr().to_string()).unwrap();
    e.state.team.enter(
        address,
        server.fingerprint().to_owned(),
        Entry::Account(name.into(), PASSWORD.into(), String::new()),
    );
    until(&mut e, "connexion", |e| e.state.team.view().is_some());
    e
}

fn json_of(s: &mut EditorState, name: &str, args: Value) -> Value {
    serde_json::from_str(&tool(s, name, args).unwrap()).unwrap()
}

/// Échange tout de suite, et attend que l'éditeur ait pris le résultat en compte.
fn exchange(e: &mut HeadlessEditor) -> Value {
    let (send, receive) = std::sync::mpsc::channel();
    let reply = Box::new(move |r| send.send(r).unwrap());
    e.state.team_sync("", true, true, Some(reply)).unwrap();
    let start = Instant::now();
    let out: Result<String, String> = loop {
        e.frame().unwrap();
        if let Ok(out) = receive.try_recv() {
            break out;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "échange trop long"
        );
        std::thread::sleep(Duration::from_millis(5));
    };
    until(e, "échange", |e| e.state.team.files.progress().is_none());
    serde_json::from_str(&out.unwrap()).unwrap()
}

/// Validation phase 222 dans l'éditeur : un projet de ce PC part à l'équipe, s'ouvre sur un autre
/// PC, et les changements passent tout seuls, sans jamais remplacer un travail non enregistré.
#[test]
fn a_project_goes_to_the_team_and_opens_elsewhere() {
    let dir = std::env::temp_dir().join(format!("se_equipe_partage_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (server, admin) = server(&dir.join("serveur"));
    let made = post(&admin, "/accounts", json!({ "name": "Léa" }));
    TeamClient::connect(admin.address(), server.fingerprint())
        .unwrap()
        .accept(made["code"].as_str().unwrap(), PASSWORD, "essai")
        .unwrap();

    let game = dir.join("pc-thomas/Attrape étoiles");
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/attrape-etoiles");
    copy_dir(&example, &game);
    std::fs::write(game.join("prod.env"), "MOT_DE_PASSE=1").unwrap();
    let mut a = at_home(&dir.join("pc-thomas"), &server, Some(&game), "Thomas");
    // L'IA de Thomas lit ce qui partirait, mais ne décide pas pour un secret.
    let early = tool(&mut a.state, "team_project_send", json!({ "send": true }));
    assert!(early.unwrap_err().contains("lire d'abord"));
    let report = json_of(&mut a.state, "team_project_send", json!({}));
    assert_eq!(report["suspects"][0]["path"], "prod.env", "{report}");
    until(&mut a, "liste", |e| e.state.team.files.report.is_some());
    let refused = tool(&mut a.state, "team_project_send", json!({ "send": true })).unwrap_err();
    assert!(refused.contains("seule la personne"), "{refused}");

    a.state.team.files.report = None;
    a.ui.team.open = true;
    a.frames(4).unwrap();
    click(&mut a, "Envoyer ce projet…");
    until(&mut a, "liste", |e| {
        place(e, "Envoyer à l'équipe").is_some()
    });
    capture(&mut a, "editeur-06-envoyer");
    click(&mut a, "Envoyer à l'équipe");
    until(&mut a, "premier envoi", |e| {
        e.state.team.files.last.is_some() && e.state.team.files.progress().is_none()
    });
    capture(&mut a, "editeur-07-partage");
    let last = a.state.team.files.last.clone().unwrap();
    assert_eq!(last.version, 1);
    assert_eq!(last.kept_here[0].path, "prod.env");

    let projects = admin.get("/projects").unwrap();
    let id = projects["projects"][0]["id"].as_str().unwrap().to_owned();
    admin
        .call(
            "PUT",
            &format!("/projects/{id}/members/l%C3%A9a"),
            Some(&json!({ "role": "developpeur" })),
        )
        .unwrap();
    let mut b = at_home(&dir.join("pc-lea"), &server, None, "Léa");
    b.ui.team.open = true;
    b.frames(4).unwrap();
    click(&mut b, "Ouvrir ce projet");
    until(&mut b, "projet ouvert", |e| e.state.project.is_some());
    let theirs = b.state.team_dir().unwrap();
    assert!(theirs.starts_with(dir.join("pc-lea/projets")));
    assert!(!theirs.join("prod.env").exists());
    let scene_a = a.state.scene_path.clone().unwrap();
    let scene_b = b.state.scene_path.clone().unwrap();
    let read = |p: &Path| std::fs::read_to_string(p).unwrap();
    assert_eq!(read(&scene_a), read(&scene_b));

    // Thomas ajoute un objet et enregistre : il apparaît chez Léa, scène ouverte.
    let add = |e: &mut HeadlessEditor, name: &str| {
        tool(&mut e.state, "create_entity", json!({ "name": name })).unwrap();
        e.frames(2).unwrap();
    };
    let shows = |e: &mut HeadlessEditor, name: &str| {
        tool(&mut e.state, "query_entities", json!({}))
            .unwrap()
            .contains(name)
    };
    add(&mut a, "Phare de Thomas");
    a.state.save_scene();
    until(&mut a, "envoi après Ctrl+S", |e| {
        e.state
            .team
            .files
            .last
            .as_ref()
            .is_some_and(|o| o.version == 2)
    });
    exchange(&mut b);
    assert!(shows(&mut b, "Phare de Thomas"));

    // Léa a un travail pas encore enregistré : rien ne bouge sous ses yeux.
    add(&mut b, "Barque de Léa");
    add(&mut a, "Pont de Thomas");
    a.state.save_scene();
    exchange(&mut a);
    let out = exchange(&mut b);
    assert_eq!(out["waiting"].as_array().unwrap().len(), 1, "{out}");
    assert!(shows(&mut b, "Barque de Léa") && !shows(&mut b, "Pont de Thomas"));
    // Elle enregistre : les deux versions sont gardées.
    b.state.save_scene();
    let out = exchange(&mut b);
    let copy = theirs.join(out["conflicts"][0]["my_version"].as_str().unwrap());
    assert!(read(&copy).contains("Barque de Léa"));
    assert!(read(&scene_b).contains("Pont de Thomas"));
    assert!(shows(&mut b, "Pont de Thomas") && !shows(&mut b, "Barque de Léa"));
    exchange(&mut a);
    assert!(
        a.state
            .team_dir()
            .unwrap()
            .join(out["conflicts"][0]["my_version"].as_str().unwrap())
            .exists()
    );

    // Historique : nommer, revenir en arrière. Léa n'en a pas le droit, l'administrateur si.
    let named = json!({ "version": 2, "name": "Avec le phare" });
    tool(&mut b.state, "team_version_name", named).unwrap();
    let list = json_of(&mut a.state, "team_history", json!({}));
    assert_eq!(list["versions"][2]["label"], "Avec le phare", "{list}");
    let back = json!({ "version": 2 });
    let refused = tool(&mut b.state, "team_restore", back.clone()).unwrap_err();
    assert!(refused.contains("ne permet pas"), "{refused}");
    a.frames(3).unwrap();
    click(&mut a, "Historique du projet");
    until(&mut a, "historique", |e| {
        e.state.team.files.history.is_some()
    });
    capture(&mut a, "editeur-08-historique");
    tool(&mut a.state, "team_restore", back).unwrap();
    until(&mut a, "retour reçu", |e| {
        e.state
            .team
            .files
            .last
            .as_ref()
            .is_some_and(|o| o.version == 5)
    });
    assert!(shows(&mut a, "Phare de Thomas") && !shows(&mut a, "Pont de Thomas"));

    // Hors ligne : l'éditeur continue, et le dit une fois.
    let status = json_of(&mut a.state, "team_status", json!({}));
    assert_eq!(
        status["files"]["shared"]["project"],
        id.as_str(),
        "{status}"
    );
    drop(server);
    until(&mut a, "éditeur libre", |e| {
        e.state.team.files.progress().is_none()
    });
    add(&mut a, "Hors ligne");
    a.state.save_scene();
    until(&mut a, "hors ligne", |e| e.state.team.files.error.is_some());
    assert!(!a.state.has_unsaved_changes());
    drop((a, b));
    std::fs::remove_dir_all(&dir).unwrap();
}
