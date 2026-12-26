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

/// Essai de dix éditeurs : durée en minutes (une heure pour valider la phase 223).
const TRIAL: &str = "SE_ESSAI_MINUTES";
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
            "délai dépassé : {what} ({:?}, {:?})\n{:?}",
            e.state.team.error,
            e.state.team.files.last,
            e.state.console,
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

/// L'ouvrir ne le met alors pas à jour, ce qui ferait une version de plus.
fn at_this_version(game: &Path) {
    let file = game.join("attrape-etoiles.seproj");
    let text = std::fs::read_to_string(&file).unwrap();
    let now = format!("engine = \"{}\"", env!("CARGO_PKG_VERSION"));
    std::fs::write(&file, text.replace("engine = \"0.1.0\"", &now)).unwrap();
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
    at_this_version(&game);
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

    // Sans le direct (phase 223) : seules les scènes enregistrées s'échangent.
    a.state.live_enable(false);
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
    b.state.live_enable(false);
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
    let out = exchange(&mut b);
    assert!(
        shows(&mut b, "Phare de Thomas"),
        "{out}\n{:?}",
        b.state.console
    );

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

/// Une IA branchée sur l'éditeur, par le même chemin qu'un vrai client MCP.
fn ai(e: &mut HeadlessEditor, name: &str, args: Value) -> Result<String, String> {
    let (request, mut reply) = se_mcp::McpRequest::new("claude", name, args);
    e.state.answer_mcp(request);
    let start = Instant::now();
    loop {
        if let Ok(out) = reply.try_recv() {
            return out.map(|out| match out.first() {
                Some(ToolContent::Text(t)) => t.clone(),
                _ => String::new(),
            });
        }
        assert!(start.elapsed() < Duration::from_secs(20), "{name} : muet");
        e.frame().unwrap();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Fait avancer les deux éditeurs jusqu'à ce que `done` soit vrai.
fn both(
    a: &mut HeadlessEditor,
    b: &mut HeadlessEditor,
    what: &str,
    mut done: impl FnMut(&mut HeadlessEditor, &mut HeadlessEditor) -> bool,
) {
    let start = Instant::now();
    while !done(a, b) {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "délai dépassé : {what}\nA {:?}\n{:?}\nB {:?}\n{:?}",
            a.state.team.live.json(),
            a.state.console,
            b.state.team.live.json(),
            b.state.console,
        );
        a.frame().unwrap();
        b.frame().unwrap();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn scene_text(e: &mut HeadlessEditor) -> String {
    let engine = &mut e.state.engine;
    se_core::scene_to_string(&mut engine.world, &engine.registry).unwrap()
}

fn has(e: &mut HeadlessEditor, name: &str) -> bool {
    scene_text(e).contains(name)
}

fn id_of(e: &mut HeadlessEditor, name: &str) -> u64 {
    let list = json_of(&mut e.state, "query_entities", json!({ "name": name }));
    let entities = list["entities"].as_array().or_else(|| list.as_array());
    entities
        .and_then(|l| l.iter().find(|x| x["name"] == name))
        .and_then(|x| x["id"].as_u64())
        .unwrap_or_else(|| panic!("{name} absent : {list}"))
}

/// Validation phase 223 dans l'éditeur : deux personnes dans la même scène en direct, une IA
/// arrêtée par une réservation, une coupure, une partie en cours, un seul enregistrement.
#[test]
fn two_people_edit_the_same_scene_live() {
    let dir = std::env::temp_dir().join(format!("se_equipe_direct_{}", std::process::id()));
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
    at_this_version(&game);
    let mut a = at_home(&dir.join("pc-thomas"), &server, Some(&game), "Thomas");
    json_of(&mut a.state, "team_project_send", json!({}));
    until(&mut a, "liste", |e| e.state.team.files.report.is_some());
    a.state
        .team_send("Attrape étoiles", Vec::new(), false, None)
        .unwrap();
    until(&mut a, "scène en direct", |e| {
        e.state.team.live.scene().is_some()
    });
    let id = admin.get("/projects").unwrap()["projects"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    admin
        .call(
            "PUT",
            &format!("/projects/{id}/members/l%C3%A9a"),
            Some(&json!({ "role": "developpeur" })),
        )
        .unwrap();
    let mut b = at_home(&dir.join("pc-lea"), &server, None, "Léa");
    let parent = b.state.projects_dir.clone();
    b.state.team_open(&id, &parent, false, None).unwrap();
    until(&mut b, "Léa dans la scène", |e| {
        e.state.team.live.scene().is_some()
    });

    // Chacun voit aussitôt ce que fait l'autre, sans enregistrer.
    tool(&mut a.state, "create_entity", json!({ "name": "Phare" })).unwrap();
    tool(&mut b.state, "create_entity", json!({ "name": "Barque" })).unwrap();
    both(&mut a, &mut b, "objets des deux côtés", |a, b| {
        has(a, "Barque") && has(b, "Phare")
    });
    assert_eq!(scene_text(&mut a), scene_text(&mut b));

    // L'IA de Léa réserve le phare ; celle de Thomas est refusée, et sait pourquoi.
    let lighthouse = id_of(&mut b, "Phare");
    let args = json!({ "objects": [lighthouse], "note": "Je peins le phare" });
    let mine: Value = serde_json::from_str(&ai(&mut b, "team_reserve", args).unwrap()).unwrap();
    both(&mut a, &mut b, "réservation vue", |a, _| {
        a.state
            .team
            .live
            .board
            .as_ref()
            .is_some_and(|b| b["holds"][0]["id"] == mine["id"])
    });
    let before = scene_text(&mut a);
    let rename = json!({ "id": lighthouse, "name": "Name", "value": "Tour" });
    let refused = ai(&mut a, "set_component", rename.clone()).unwrap_err();
    for part in [
        "« Phare »",
        "l'IA de Léa",
        "Je peins le phare",
        "autre chose",
        "demander la place",
    ] {
        assert!(refused.contains(part), "{refused}");
    }
    assert_eq!(before, scene_text(&mut a));
    let again = ai(&mut a, "team_reserve", json!({ "objects": [lighthouse] })).unwrap_err();
    assert!(again.contains("l'IA de Léa"), "{again}");
    // Elle demande la place, et note ce qu'elle fait en attendant.
    let ask = json!({ "id": mine["id"], "text": "Il me faut le phare" });
    let asked: Value = serde_json::from_str(&ai(&mut a, "team_ask_place", ask).unwrap()).unwrap();
    assert!(asked["wait_seconds"].as_u64().unwrap() <= 300, "{asked}");
    ai(&mut a, "team_note", json!({ "text": "Je fais la plage" })).unwrap();
    let work: Value = serde_json::from_str(&ai(&mut b, "team_work", json!({})).unwrap()).unwrap();
    assert!(work["read_me"].as_str().unwrap().contains("jamais"));
    assert!(work.to_string().contains("Je fais la plage"), "{work}");
    assert_eq!(work["holds"][0]["asks"][0]["text"], "Il me faut le phare");
    for (e, name) in [
        (&mut a, "editeur-09-qui-fait-quoi"),
        (&mut b, "editeur-10-place"),
    ] {
        e.ui.team.work.open = true;
        e.frames(8).unwrap();
        capture(e, name);
    }
    // Un script réservé non plus ne se réécrit pas, même hors de la scène.
    let script = json!({ "path": "assets/scripts/etoile.luau" });
    let held: Value = serde_json::from_str(&ai(&mut b, "team_reserve", script).unwrap()).unwrap();
    both(&mut a, &mut b, "script réservé", |a, _| {
        let board = a.state.team.live.board.as_ref().unwrap();
        board["holds"].as_array().unwrap().len() == 2
    });
    let write = json!({ "path": "etoile.luau", "source": "-- à moi", "confirm": true });
    let refused = ai(&mut a, "write_script", write).unwrap_err();
    assert!(refused.contains("l'IA de Léa"), "{refused}");
    ai(&mut b, "team_release", json!({ "id": held["id"] })).unwrap();
    b.frames(20).unwrap();
    // Léa, elle, passe devant sa propre IA ; elle libère, et l'IA de Thomas peut enfin.
    click(&mut b, "Libérer");
    both(&mut a, &mut b, "place libre", |a, _| {
        let board = a.state.team.live.board.as_ref().unwrap();
        board["holds"].as_array().unwrap().is_empty()
    });
    ai(&mut a, "set_component", rename).unwrap();
    both(&mut a, &mut b, "nom changé", |_, b| has(b, "Tour"));

    // Ctrl+S chez Léa : une seule version, et les deux dossiers ont le même fichier.
    b.state.save_scene();
    both(&mut a, &mut b, "enregistré pour tous", |a, b| {
        [a, b]
            .iter()
            .all(|e| e.state.team.live.all_saved() && !e.state.has_unsaved_changes())
    });
    let read = |e: &HeadlessEditor| std::fs::read(e.state.scene_path.as_ref().unwrap()).unwrap();
    exchange(&mut a);
    let out = exchange(&mut b);
    assert!(out["conflicts"].as_array().unwrap().is_empty(), "{out}");
    assert_eq!(read(&a), read(&b));
    let history = admin
        .get(&format!("/projects/{id}/versions?limit=10"))
        .unwrap();
    assert_eq!(
        history["versions"].as_array().unwrap().len(),
        2,
        "{history}"
    );

    // Thomas joue pendant que Léa continue : sa partie n'en sait rien, sa scène oui.
    a.state.play();
    tool(&mut b.state, "create_entity", json!({ "name": "Mouette" })).unwrap();
    for _ in 0..60 {
        a.frame().unwrap();
        b.frame().unwrap();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!has(&mut a, "Mouette"));
    a.state.stop();
    assert!(has(&mut a, "Mouette"));

    // Annuler ne défait que ses propres gestes.
    a.state.undo();
    both(&mut a, &mut b, "annulé chez les deux", |a, b| {
        has(a, "Phare") && has(b, "Phare")
    });
    assert!(has(&mut a, "Mouette") && has(&mut b, "Barque"));
    assert_eq!(scene_text(&mut a), scene_text(&mut b));

    // Léa part : Thomas continue, et la dernière personne sortie enregistre tout.
    drop(b);
    tool(&mut a.state, "create_entity", json!({ "name": "Port" })).unwrap();
    until(&mut a, "envoyé", |e| {
        e.state.collab.as_ref().unwrap().settled() && !e.state.team.live.all_saved()
    });
    a.state.new_scene();
    let scene = |n: u64| {
        let v = admin
            .get(&format!("/projects/{id}/versions?limit=1"))
            .unwrap();
        v["versions"][0]["n"].as_u64().unwrap() >= n
    };
    until(&mut a, "dernière version", |_| scene(3));
    drop((a, server));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Réponse attendue d'un outil.
type Answer = Box<dyn FnMut() -> Option<Result<(), String>>>;

/// Un éditeur sans fenêtre, tenu par son propre fil.
struct Bot {
    state: EditorState,
    ai: bool,
    seed: u64,
    replies: Vec<Answer>,
    refused: usize,
    done: usize,
}

impl Bot {
    fn open(dir: &Path, address: &str, print: &str, name: &str, ai: bool, seed: u64) -> Self {
        let mut state = EditorState::new(dir.join("assets"), dir.join("mcp.toml")).unwrap();
        state.recent_file = dir.join("projets.json");
        state.projects_dir = dir.join("projets");
        state.team.enter(
            se_team::client::ServerAddress::parse(address).unwrap(),
            print.to_owned(),
            Entry::Account(name.into(), PASSWORD.into(), String::new()),
        );
        Self {
            state,
            ai,
            seed,
            replies: Vec::new(),
            refused: 0,
            done: 0,
        }
    }

    fn below(&mut self, n: u64) -> u64 {
        self.seed = self
            .seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.seed >> 33) % n
    }

    /// Une image : ce que fait la fenêtre, sans rien dessiner.
    fn frame(&mut self) {
        self.state.team.poll();
        self.state.team_tick();
        self.state.update(Duration::from_millis(16));
        let (mut refused, mut done) = (0, 0);
        self.replies.retain_mut(|r| match r() {
            Some(Ok(())) => {
                done += 1;
                false
            }
            Some(Err(_)) => {
                refused += 1;
                false
            }
            None => true,
        });
        self.refused += refused;
        self.done += done;
        std::thread::sleep(Duration::from_millis(16));
    }

    fn wait(&mut self, what: &str, done: impl Fn(&EditorState) -> bool) {
        let start = Instant::now();
        while !done(&self.state) {
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "{what} : {:?} {}",
                self.state.console,
                self.state.team.live.json()
            );
            self.frame();
        }
    }

    fn tool(&mut self, name: &str, args: Value) {
        let client = if self.ai {
            "claude"
        } else {
            se_command::CommandSource::EDITOR_CLIENT
        };
        let (request, mut reply) = se_mcp::McpRequest::new(client, name, args);
        self.state.answer_mcp(request);
        self.replies
            .push(Box::new(move || Some(reply.try_recv().ok()?.map(|_| ()))));
    }

    /// Un geste au hasard.
    fn act(&mut self) {
        let ids: Vec<u64> = se_command::existing_ids(&mut self.state.engine.world)
            .iter()
            .map(|i| i.0)
            .collect();
        let one = if ids.is_empty() {
            0
        } else {
            let n = self.below(ids.len() as u64);
            ids[usize::try_from(n).unwrap()]
        };
        let (x, y) = (self.below(400) as f64 / 10.0, self.below(400) as f64 / 10.0);
        match self.below(100) {
            0..25 if ids.len() < 400 => {
                let name = format!("Objet {}", self.below(100_000));
                self.tool("create_entity", json!({ "name": name }));
            }
            0..65 => {
                let value = json!({ "translation": [x, y] });
                let args = json!({ "id": one, "name": "Transform", "value": value });
                self.tool("set_component", args);
            }
            65..75 => {
                let args = json!({ "id": one, "name": "Name", "value": format!("Nom {x}") });
                self.tool("set_component", args);
            }
            75..80 => self.tool("delete_entity", json!({ "id": one, "confirm": true })),
            80..86 => self.state.undo(),
            86..88 => self.state.redo(),
            88..90 => self.state.save_scene(),
            90..92 if !self.ai => {
                self.state.play();
                for _ in 0..30 {
                    self.frame();
                }
                self.state.stop();
            }
            90..95 if self.ai => {
                let args = json!({ "objects": [one], "note": "Je m'en occupe" });
                self.tool("team_reserve", args);
            }
            95..97 if self.ai => self.tool("team_release", json!({})),
            97..99 if self.ai => self.tool("team_note", json!({ "text": format!("Vers {x}") })),
            _ => self.state.selected = Some(se_command::EntityId(one)),
        }
    }

    fn scene(&mut self) -> String {
        let engine = &mut self.state.engine;
        se_core::scene_to_string(&mut engine.world, &engine.registry).unwrap()
    }
}

/// Validation phase 223 : dix éditeurs, dont cinq conduits par une IA, travaillent dans la même
/// scène, le serveur redémarre au milieu, et tous finissent avec le même projet.
#[test]
fn ten_editors_end_with_the_same_project() {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU8, Ordering};
    let minutes: f64 = std::env::var(TRIAL).map_or(0.15, |m| m.parse().unwrap());
    let length = Duration::from_secs_f64(minutes * 60.0);
    let dir = std::env::temp_dir().join(format!("se_equipe_dix_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (first, admin) = server(&dir.join("serveur"));
    let (address, print) = (first.addr(), first.fingerprint().to_owned());
    let game = dir.join("pc-0/projets/Attrape");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/attrape-etoiles"),
        &game,
    );
    at_this_version(&game);
    let text = address.to_string();
    let mut thomas = Bot::open(&dir.join("pc-0"), &text, &print, "Thomas", false, 1);
    thomas.wait("connexion", |s| s.team.view().is_some());
    thomas.state.open_project(&game).unwrap();
    thomas.state.team_examine(None).unwrap();
    thomas.wait("liste", |s| s.team.files.report.is_some());
    thomas
        .state
        .team_send("Attrape", Vec::new(), false, None)
        .unwrap();
    thomas.wait("envoi", |s| s.team.live.scene().is_some());
    drop(thomas);
    let id = admin.get("/projects").unwrap()["projects"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for n in 1..10 {
        let made = post(&admin, "/accounts", json!({ "name": format!("Dev{n}") }));
        TeamClient::connect(admin.address(), &print)
            .unwrap()
            .accept(made["code"].as_str().unwrap(), PASSWORD, "essai")
            .unwrap();
        admin
            .call(
                "PUT",
                &format!("/projects/{id}/members/dev{n}"),
                Some(&json!({ "role": "developpeur" })),
            )
            .unwrap();
    }

    // 0 : travail ; 1 : tout le monde pose ses outils ; 2 : enregistré ; 3 : fin.
    let phase = AtomicU8::new(0);
    let shown = Mutex::new(vec![(false, String::new()); 10]);
    let totals = Mutex::new((0, 0, 0));
    std::thread::scope(|scope| {
        for n in 0..10_usize {
            let (dir, text, print, id) = (&dir, &text, &print, &id);
            let (phase, shown, totals, game) = (&phase, &shown, &totals, &game);
            scope.spawn(move || {
                let name = if n == 0 {
                    "Thomas".to_owned()
                } else {
                    format!("Dev{n}")
                };
                let pc = dir.join(format!("pc-{n}"));
                let mut bot = Bot::open(&pc, text, print, &name, n >= 5, n as u64 + 7);
                bot.wait("connexion", |s| s.team.view().is_some());
                if n == 0 {
                    bot.state.open_project(game).unwrap();
                } else {
                    let parent = bot.state.projects_dir.clone();
                    bot.state.team_open(id, &parent, false, None).unwrap();
                }
                bot.wait("scène en direct", |s| s.team.live.scene().is_some());
                while phase.load(Ordering::Relaxed) == 0 {
                    bot.act();
                    for _ in 0..=bot.below(12) {
                        bot.frame();
                    }
                }
                while phase.load(Ordering::Relaxed) < 2 {
                    bot.frame();
                    let live =
                        bot.state.team.live.scene().is_some() && bot.state.team.live.online();
                    let quiet = live
                        && bot.replies.is_empty()
                        && bot.state.collab.as_ref().is_some_and(|c| c.settled());
                    let scene = bot.scene();
                    shown.lock().unwrap()[n] = (quiet, scene);
                }
                if n == 3 {
                    bot.state.save_scene();
                }
                bot.wait("enregistré pour tous", |s| {
                    s.team.live.all_saved() && !s.has_unsaved_changes()
                });
                bot.state.team_sync("", true, false, None).unwrap();
                for _ in 0..60 {
                    bot.frame();
                }
                bot.wait("dernier échange", |s| s.team.files.progress().is_none());
                let last = bot.state.team.files.last.clone().unwrap();
                assert!(
                    last.kept_here.is_empty() && last.waiting.is_empty(),
                    "{last:?}"
                );
                let file = std::fs::read_to_string(bot.state.scene_path.as_ref().unwrap());
                shown.lock().unwrap()[n] = (true, file.unwrap());
                let mut totals = totals.lock().unwrap();
                totals.0 += bot.done;
                totals.1 += bot.refused;
                totals.2 += 1;
            });
        }
        std::thread::sleep(length / 2);
        drop(first);
        std::thread::sleep(Duration::from_secs(2));
        let config = TeamConfig {
            address: "127.0.0.1".into(),
            bind: [127, 0, 0, 1].into(),
            port: address.port(),
            ..TeamConfig::default()
        };
        let team = Arc::new(Team::open(&dir.join("serveur")).unwrap());
        let second = TeamServer::start(team, config).unwrap();
        std::thread::sleep(length / 2);
        phase.store(1, Ordering::Relaxed);
        let start = Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(300));
            let shown = shown.lock().unwrap();
            if shown.iter().all(|(quiet, s)| *quiet && *s == shown[0].1) {
                break;
            }
            if start.elapsed() > Duration::from_secs(60) {
                let quiet: Vec<_> = shown.iter().map(|(q, s)| (*q, s.len())).collect();
                phase.store(3, Ordering::Relaxed);
                panic!("scènes différentes ou travail en route : {quiet:?}");
            }
        }
        phase.store(2, Ordering::Relaxed);
        // Les dix finissent avant que le serveur s'arrête.
        let start = Instant::now();
        while totals.lock().unwrap().2 < 10 {
            assert!(
                start.elapsed() < Duration::from_secs(150),
                "fin trop longue"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        drop(second);
    });
    let shown = shown.into_inner().unwrap();
    assert!(
        shown.iter().all(|(_, s)| *s == shown[0].1),
        "fichiers différents"
    );
    let conflicts: Vec<_> = (0..10)
        .flat_map(|n| find(&dir.join(format!("pc-{n}")), se_team::sync::CONFLICTS_DIR))
        .collect();
    assert!(conflicts.is_empty(), "{conflicts:?}");
    let (done, refused, _) = totals.into_inner().unwrap();
    println!("{minutes} min, {done} gestes acceptés, {refused} refusés");
    std::fs::remove_dir_all(&dir).unwrap();
}

fn find(dir: &Path, name: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.path().ends_with(name) {
            out.push(e.path());
        } else if e.path().is_dir() {
            out.extend(find(&e.path(), name));
        }
    }
    out
}
