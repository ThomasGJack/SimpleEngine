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
use se_net::{ClientOptions, ClientState, MoveInput, NetClient};
use se_team::client::TeamClient;
use se_team::sync::{Options, Shared};
use serde_json::{Value, json};

const SERVER: &str = env!("CARGO_BIN_EXE_server");
const SCRIPT: &str = "assets/resources/loup/server/main.luau";

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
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
    let journal = thomas.get("/projects/loup/journal").unwrap().to_string();
    assert!(journal.contains("2 heures sans joueur"), "{journal}");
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
                "function on_tick(dt: number)\n    for i = 1, 3 do\n        world.spawn({ Name = \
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
