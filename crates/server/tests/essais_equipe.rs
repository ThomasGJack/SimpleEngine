//! Validation phase 224 : un vrai serveur d'équipe lance de vrais serveurs de jeu, sous limites.
//! Linux : les limites de mémoire et la priorité viennent du système.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used)]

#[path = "../../team/tests/commun/mod.rs"]
mod commun;

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use commun::{Lab, post, put};
use editor::headless::HeadlessEditor;
use editor::state::EditorState;
use editor::team::Entry;
use egui::PointerButton;
use egui::accesskit::Role;
use se_net::{ClientOptions, ClientState, MoveInput, NetClient};
use se_team::client::TeamClient;
use se_team::sync::{Options, Shared};
use serde_json::{Value, json};

const SERVER: &str = env!("CARGO_BIN_EXE_server");
const SCRIPT: &str = "assets/resources/loup/server/main.luau";

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        if self.0.is_file() {
            let _ = std::fs::remove_file(&self.0);
        } else {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let to = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

/// L'exemple « Le loup », dans un dossier à part.
fn wolf_game() -> Dir {
    let dir = Dir(commun::folder("loup"));
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/loup");
    copy(&example, &dir.0);
    dir
}

fn share(client: &TeamClient, id: &str, dir: &Dir) {
    let mut shared = if dir.0.join(".simpleengine/equipe.json").exists() {
        Shared::open(&dir.0).unwrap()
    } else {
        Shared::send(&dir.0, client, id, id).unwrap()
    };
    shared
        .sync(
            client,
            &Options {
                engine: env!("CARGO_PKG_VERSION"),
                me: "Thomas",
                message: "",
                hold: &BTreeSet::new(),
                live: &BTreeMap::new(),
                stop: &AtomicBool::new(false),
                progress: &|_| {},
            },
        )
        .unwrap();
}

fn project(admin: &TeamClient, name: &str, dir: &Dir) {
    let made = post(admin, "/projects", json!({ "name": name })).unwrap();
    assert_eq!(made["id"], name);
    share(admin, name, dir);
}

fn launch(client: &TeamClient, id: &str, version: Option<u64>) -> u64 {
    let what = json!({ "version": version });
    post(client, &format!("/projects/{id}/trials"), what).unwrap()["id"]
        .as_u64()
        .unwrap()
}

fn seen(client: &TeamClient, id: &str, n: u64) -> Value {
    client.get(&format!("/projects/{id}/trials/{n}")).unwrap()
}

/// Attend que le serveur `n` vérifie `ok`.
fn wait(client: &TeamClient, id: &str, n: u64, seconds: u64, ok: impl Fn(&Value) -> bool) -> Value {
    let asked = Instant::now();
    loop {
        let t = seen(client, id, n);
        if ok(&t) {
            return t;
        }
        assert!(asked.elapsed() < Duration::from_secs(seconds), "{t:#}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn phase(name: &str) -> impl Fn(&Value) -> bool {
    move |t| t["phase"] == name
}

fn enter(t: &Value, password: &str) -> NetClient {
    let addr: SocketAddr = t["address"].as_str().unwrap().parse().unwrap();
    let mut options = ClientOptions::new(addr, "Léa");
    options.password = Some(password.to_owned());
    NetClient::connect(options).unwrap()
}

fn turn(client: &mut NetClient, seconds: f64, ok: impl Fn(&NetClient) -> bool) -> bool {
    let (started, step) = (Instant::now(), Duration::from_millis(10));
    while started.elapsed().as_secs_f64() < seconds {
        client.update(step, MoveInput::default());
        if ok(client) {
            return true;
        }
        std::thread::sleep(step);
    }
    false
}

fn joined(c: &NetClient) -> bool {
    matches!(c.state(), ClientState::Connected) && c.player().is_some()
}

#[test]
fn a_game_is_launched_joined_restarted_and_stopped() {
    let (lab, thomas) = Lab::with_game("essai", SERVER);
    let game = wolf_game();
    project(&thomas, "loup", &game);
    // Une version nommée, puis une autre où le jeu ne démarre plus.
    let label = json!({ "label": "Démo" });
    post(&thomas, "/projects/loup/versions/1/label", label).unwrap();
    let config = game.0.join("assets/serveur.seserver");
    let broken = std::fs::read_to_string(&config).unwrap() + "\ncouleur = 3\n";
    std::fs::write(&config, broken).unwrap();
    share(&thomas, "loup", &game);

    let asked = Instant::now();
    let n = launch(&thomas, "loup", Some(1));
    let t = wait(&thomas, "loup", n, 30, phase("open"));
    assert_eq!(t["label"], "Démo");
    let password = t["password"].as_str().unwrap();
    let mut lea = enter(&t, password);
    assert!(turn(&mut lea, 20.0, joined), "{:?}", lea.state());
    println!(
        "du clic à la partie rejointe : {:.1} s",
        asked.elapsed().as_secs_f64()
    );
    assert!(asked.elapsed() < Duration::from_secs(30));

    // Sans le mot de passe, personne n'entre.
    let mut stranger = enter(&t, "faux");
    assert!(turn(&mut stranger, 10.0, |c| matches!(
        c.state(),
        ClientState::Rejected(_)
    )));

    // Joueurs, mémoire et journal se voient.
    turn(&mut lea, 7.0, |_| false);
    let t = seen(&thomas, "loup", n);
    assert_eq!(t["players"], 1, "{t:#}");
    assert!(t["memory_mb"].as_u64().unwrap() > 0, "{t:#}");
    assert!(t["log"].to_string().contains("Léa"), "{t:#}");
    // Une seule entrée refusée : celle de l'intrus, pas notre propre essai.
    assert_eq!(t["log"].to_string().matches("refus du client").count(), 1);

    // Redémarré, il se rejoint avec la même adresse et le même mot de passe.
    let path = format!("/projects/loup/trials/{n}");
    post(&thomas, &format!("{path}/restart"), json!({})).unwrap();
    let t = wait(&thomas, "loup", n, 30, phase("open"));
    assert!(turn(&mut enter(&t, password), 20.0, joined));

    // L'état actuel ne démarre pas : le motif est dans le journal, le premier serveur continue.
    let bad = launch(&thomas, "loup", None);
    let t = wait(&thomas, "loup", bad, 30, phase("over"));
    assert!(t["log"].to_string().contains("couleur"), "{t:#}");
    assert_eq!(seen(&thomas, "loup", n)["phase"], "open");

    thomas.call("DELETE", &path, None).unwrap();
    let t = wait(&thomas, "loup", n, 15, phase("over"));
    assert_eq!(t["why"], "arrêté par Thomas");

    // Deux heures sans joueur.
    let n = launch(&thomas, "loup", Some(1));
    wait(&thomas, "loup", n, 30, phase("open"));
    lab.team().advance_clock(2 * 3600 - 60);
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(seen(&thomas, "loup", n)["phase"], "open");
    lab.team().advance_clock(60);
    let t = wait(&thomas, "loup", n, 15, phase("over"));
    assert_eq!(t["why"], "arrêté tout seul après 2 heures sans joueur");
    let written = || {
        let journal = thomas.get("/projects/loup/journal").unwrap().to_string();
        journal.contains("2 heures sans joueur")
    };
    let asked = Instant::now();
    while !written() {
        assert!(asked.elapsed() < Duration::from_secs(5), "journal");
        std::thread::sleep(Duration::from_millis(50));
    }
    // Rien de la partie n'est revenu dans le projet.
    assert_eq!(thomas.get("/projects/loup/state").unwrap()["version"], 2);
}

#[test]
fn a_mad_script_disturbs_neither_the_team_nor_the_other_servers() {
    let (_lab, thomas) = Lab::with_game("fou", SERVER);
    let limits = json!({ "servers": 4, "memory_mb": 300, "players": 4, "idle_minutes": 60 });
    let mut others = Vec::new();
    for (name, script) in [
        ("sage", None),
        (
            "boucle",
            Some("function on_tick(dt: number)\n    while true do\n    end\nend\n"),
        ),
        (
            "tableau",
            Some(
                "local all = {}\nfunction on_tick(dt: number)\n    for i = 1, 50 do\n        \
                 table.insert(all, string.rep(\"x\", 1000000) .. #all)\n    end\nend\n",
            ),
        ),
        (
            "monde",
            Some(
                "function on_tick(dt: number)\n    for i = 1, 3 do\n        entity.create({ Name = \
                 \"x\", Data = { text = string.rep(\"x\", 1000000) } })\n    end\nend\n",
            ),
        ),
    ] {
        let game = wolf_game();
        if let Some(script) = script {
            std::fs::write(game.0.join(SCRIPT), script).unwrap();
        }
        project(&thomas, name, &game);
        let sheet = json!({ "name": name, "description": "", "tests": limits });
        thomas
            .call("PATCH", &format!("/projects/{name}"), Some(&sheet))
            .unwrap();
        others.push((name, launch(&thomas, name, None)));
    }
    let good = wait(&thomas, "sage", others[0].1, 60, phase("open"));
    let mut lea = enter(&good, good["password"].as_str().unwrap());
    assert!(turn(&mut lea, 20.0, joined));

    // Trente secondes avec les trois fous : l'équipe et le bon serveur ne sentent rien.
    let started = Instant::now();
    let mut worst = Duration::ZERO;
    while started.elapsed() < Duration::from_secs(30) {
        let asked = Instant::now();
        thomas.get("/projects/sage/files").unwrap();
        worst = worst.max(asked.elapsed());
        assert!(!turn(&mut lea, 0.3, |c| !joined(c)), "{:?}", lea.state());
    }
    println!("réponse la plus lente du serveur d'équipe : {worst:?}");
    assert!(worst < Duration::from_secs(1), "{worst:?}");

    for (name, n) in &others[1..] {
        let t = seen(&thomas, name, *n);
        println!("{name} : {} {} {} Mo", t["phase"], t["why"], t["memory_mb"]);
        assert!(t["memory_mb"].as_u64().unwrap() <= 300, "{t:#}");
        if *name == "monde" {
            assert_eq!(t["phase"], "over", "{t:#}");
            assert!(t["why"].as_str().unwrap().contains("300 Mo"), "{t:#}");
        } else {
            let log = t["log"].to_string();
            assert!(log.contains("main.luau"), "{t:#}");
        }
    }
}

#[test]
fn only_an_allowed_account_launches_a_server() {
    let (lab, thomas) = Lab::with_game("droits", SERVER);
    let game = wolf_game();
    project(&thomas, "loup", &game);
    let lea = lab.person(&thomas, "Lea");
    let max = lab.person(&thomas, "Max");
    let member = |role: &str, extra: Value| json!({ "role": role, "extra": extra });
    let set = |who: &str, m: Value| put(&thomas, &format!("/projects/loup/members/{who}"), m);
    set("lea", member("developpeur", json!([]))).unwrap();
    set("max", member("lecteur", json!([]))).unwrap();

    let e = post(&lea, "/projects/loup/trials", json!({})).unwrap_err();
    assert!(e.to_string().contains("lancer un serveur de test"), "{e}");
    let e = post(&lea.for_ai(), "/projects/loup/trials", json!({})).unwrap_err();
    assert!(e.to_string().contains("lancer un serveur de test"), "{e}");
    assert!(max.get("/projects/loup/trials").is_err());

    let n = launch(&thomas, "loup", None);
    wait(&thomas, "loup", n, 30, phase("open"));
    // Léa peut jouer, mais ni lire le journal, ni arrêter.
    let list = lea.get("/projects/loup/trials").unwrap();
    assert_eq!(list["can_manage"], false);
    let t = &list["servers"][0];
    assert!(turn(
        &mut enter(t, t["password"].as_str().unwrap()),
        20.0,
        joined
    ));
    let path = format!("/projects/loup/trials/{n}");
    assert!(lea.get(&path).is_err());
    assert!(lea.call("DELETE", &path, None).is_err());
    assert!(post(&lea, &format!("{path}/restart"), json!({})).is_err());

    // Avec le droit en plus, elle y arrive, jusqu'à la limite du projet.
    set("lea", member("developpeur", json!(["test_server"]))).unwrap();
    let second = launch(&lea, "loup", None);
    let e = post(&lea, "/projects/loup/trials", json!({})).unwrap_err();
    assert!(e.to_string().contains("2 serveur(s)"), "{e}");
    let sheet = json!({ "name": "loup", "tests": { "servers": 9 } });
    assert!(lea.call("PATCH", "/projects/loup", Some(&sheet)).is_err());
    let e = lea.get("/projects/loup/trials/99").unwrap_err();
    assert!(e.to_string().contains(&format!("{n}, {second}")), "{e}");

    // Un jeu solo n'a pas de serveur ; le refus dit quoi faire.
    let solo = wolf_game();
    std::fs::write(solo.0.join("loup.seproj"), "name = \"Solo\"").unwrap();
    project(&thomas, "solo", &solo);
    let e = post(&thomas, "/projects/solo/trials", json!({})).unwrap_err();
    assert!(e.to_string().contains("make_multiplayer"), "{e}");
}

/// L'éditeur de `name`, sur la copie `game`, connecté au serveur d'équipe.
fn editor_of(lab: &Lab, home: &Dir, game: &Path, name: &str) -> HeadlessEditor {
    let mut state = EditorState::new(home.0.join("assets"), home.0.join("mcp.toml")).unwrap();
    state.recent_file = home.0.join("projets.json");
    let mut e = HeadlessEditor::new(state, (1280, 800)).unwrap();
    e.state.open_project(game).unwrap();
    e.state.team.enter(
        lab.address(),
        lab.server().fingerprint().to_owned(),
        Entry::Account(name.into(), commun::PASSWORD.into(), String::new()),
    );
    until(&mut e, "connexion", |e| e.state.team.view().is_some());
    e
}

fn until(e: &mut HeadlessEditor, what: &str, done: impl Fn(&HeadlessEditor) -> bool) {
    let start = Instant::now();
    while !done(e) {
        assert!(
            start.elapsed() < Duration::from_secs(40),
            "délai dépassé : {what} ({:?}, {:?})\n{:?}",
            e.state.team.error,
            e.state.team.trials.error,
            e.state.console,
        );
        e.frame().unwrap();
        std::thread::sleep(Duration::from_millis(10));
    }
    e.frames(3).unwrap();
}

/// Une IA branchée sur l'éditeur, par le même chemin qu'un vrai client MCP.
fn ai(e: &mut HeadlessEditor, name: &str, args: Value) -> Result<String, String> {
    let (request, mut reply) = se_mcp::McpRequest::new("claude", name, args);
    e.state.ask_tool(request);
    let start = Instant::now();
    loop {
        if let Ok(out) = reply.try_recv() {
            return out.map(|out| match out.first() {
                Some(se_mcp::ToolContent::Text(t)) => t.clone(),
                _ => String::new(),
            });
        }
        assert!(start.elapsed() < Duration::from_secs(30), "{name} : muet");
        e.frame().unwrap();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn click(e: &mut HeadlessEditor, label: &str) {
    let found = e
        .widgets()
        .iter()
        .rfind(|w| w.label == label && w.role == Role::Button)
        .map(|w| w.rect.center());
    let pos = found.unwrap_or_else(|| {
        let seen: Vec<_> = e.widgets().iter().map(|w| w.label.as_str()).collect();
        panic!("« {label} » absent : {seen:?}")
    });
    e.click_at(pos, PointerButton::Primary, 1).unwrap();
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

fn first(e: &HeadlessEditor, key: &str) -> Value {
    let board = e.state.team.trials.board.as_ref();
    board.map_or(Value::Null, |b| b["servers"][0][key].clone())
}

/// Faux jeu à côté de l'éditeur : il note comment on l'a lancé.
fn fake_game(notes: &Path) -> Dir {
    use std::os::unix::fs::PermissionsExt as _;
    let place = std::env::current_exe().unwrap().with_file_name("client");
    let text = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{0}.part'\nmv '{0}.part' '{0}'\necho bonjour\nexec sleep 60\n",
        notes.display()
    );
    std::fs::write(&place, text).unwrap();
    std::fs::set_permissions(&place, std::fs::Permissions::from_mode(0o755)).unwrap();
    Dir(place)
}

/// Le même geste par le bouton et par une IA : déployer, rejoindre, redémarrer, arrêter ; et le
/// même refus sans le droit.
#[test]
fn the_editor_and_its_ai_launch_and_join_a_server() {
    let (lab, thomas) = Lab::with_game("editeur", SERVER);
    let game = wolf_game();
    let seproj = game.0.join("loup.seproj");
    let text = std::fs::read_to_string(&seproj).unwrap();
    let now = format!("engine = \"{}\"", env!("CARGO_PKG_VERSION"));
    std::fs::write(&seproj, text.replace("engine = \"0.1.0\"", &now)).unwrap();
    project(&thomas, "loup", &game);
    lab.person(&thomas, "Lea");
    let member = json!({ "role": "developpeur", "extra": [] });
    put(&thomas, "/projects/loup/members/lea", member).unwrap();
    let notes = lab.root.join("lancement.txt");
    let fake = fake_game(&notes);

    let (home, other) = (Dir(commun::folder("pc")), Dir(commun::folder("pc")));
    let mut e = editor_of(&lab, &home, &game.0, "Thomas");
    ai(&mut e, "create_entity", json!({ "name": "Phare" })).unwrap();
    e.ui.team.trials.open = true;
    until(&mut e, "liste", |e| e.state.team.trials.board.is_some());
    capture(&mut e, "editeur-11-aucun-serveur");
    click(&mut e, "Déployer un serveur de test");
    until(&mut e, "serveur ouvert", |e| first(e, "phase") == "open");
    capture(&mut e, "editeur-12-serveur-ouvert");
    // Le travail à l'écran est parti avec.
    let version = first(&e, "version").as_u64().unwrap();
    assert!(version > 1);

    click(&mut e, "Rejoindre");
    until(&mut e, "jeu lancé", |_| notes.exists());
    let args = std::fs::read_to_string(&notes).unwrap();
    let args: Vec<&str> = args.lines().collect();
    let after = |flag: &str| {
        let i = args.iter().position(|a| *a == flag).unwrap();
        args[i + 1].to_owned()
    };
    assert_eq!(after("--connect"), first(&e, "address"));
    assert_eq!(after("--password"), first(&e, "password"));
    assert_eq!(after("--name"), "Thomas");
    let assets = PathBuf::from(after("--assets"));
    assert!(assets.ends_with(format!(".simpleengine/essais/{version}/assets")));
    let scene = std::fs::read_to_string(assets.join("scenes/cour.sescene")).unwrap();
    assert!(scene.contains("Phare"));
    until(&mut e, "message du jeu", |e| {
        e.state.console.iter().any(|l| l.text.contains("bonjour"))
    });

    // La même chose par une IA.
    let list: Value =
        serde_json::from_str(&ai(&mut e, "team_test_servers", json!({})).unwrap()).unwrap();
    let n = list["servers"][0]["id"].as_u64().unwrap();
    ai(&mut e, "team_test_restart", json!({ "id": n })).unwrap();
    wait(&thomas, "loup", n, 30, phase("open"));
    std::fs::remove_file(&notes).unwrap();
    ai(&mut e, "team_test_join", json!({ "id": n })).unwrap();
    until(&mut e, "jeu relancé", |_| notes.exists());
    let made = ai(&mut e, "team_test_start", json!({ "version": 1 })).unwrap();
    let made: Value = serde_json::from_str(&made).unwrap();
    let second = made["id"].as_u64().unwrap();
    let t = wait(&thomas, "loup", second, 30, phase("open"));
    assert_eq!((&t["version"], &t["ai"]), (&json!(1), &json!(true)));
    let refused = ai(&mut e, "team_test_start", json!({})).unwrap_err();
    assert!(refused.contains("limite atteinte"), "{refused}");
    let refused = ai(&mut e, "team_test_join", json!({ "id": 99 })).unwrap_err();
    assert!(refused.contains("99"), "{refused}");
    until(&mut e, "deux serveurs", |e| first(e, "id") == second);
    capture(&mut e, "editeur-13-deux-serveurs");

    // Léa joue, mais ne lance rien : ni par la fenêtre, ni par son IA.
    let copy = Dir(commun::folder("lea"));
    let lea = lab.sign_in("Lea");
    Shared::receive(&copy.0, &lea, "loup", "loup").unwrap();
    share(&lea, "loup", &copy);
    let mut l = editor_of(&lab, &other, &copy.0, "Lea");
    l.ui.team.trials.open = true;
    until(&mut l, "liste de Léa", |e| {
        e.state.team.trials.board.is_some()
    });
    let has = |e: &HeadlessEditor, label: &str| e.widgets().iter().any(|w| w.label == label);
    assert!(has(&l, "Rejoindre"));
    assert!(!has(&l, "Déployer un serveur de test") && !has(&l, "Redémarrer"));
    capture(&mut l, "editeur-14-sans-le-droit");
    for (tool, args) in [
        ("team_test_start", json!({})),
        ("team_test_stop", json!({ "id": n })),
        ("team_test_restart", json!({ "id": n })),
    ] {
        let refused = ai(&mut l, tool, args).unwrap_err();
        assert!(refused.contains("lancer un serveur de test"), "{refused}");
    }

    ai(&mut e, "team_test_stop", json!({ "id": n })).unwrap();
    wait(&thomas, "loup", n, 15, phase("over"));
    // Le second, par la fenêtre, une fois l'arrêt du premier affiché.
    until(&mut e, "premier arrêté", |e| {
        let board = e.state.team.trials.board.as_ref();
        board.is_some_and(|b| b["servers"][1]["phase"] == "over")
    });
    click(&mut e, "Arrêter");
    until(&mut e, "arrêté", |e| first(e, "phase") == "over");
    drop(fake);
}
